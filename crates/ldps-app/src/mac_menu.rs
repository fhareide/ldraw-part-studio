//! The menus in the Mac's own menu bar at the top of the screen, where the
//! window then has none. The bar stays there in full screen. The app hands over its menus each frame ([`set`]); a menu is filled
//! when it opens, and what is chosen waits for the app's next frame ([`take`]).

use crate::actions::Action;
use crate::dock::Pane;
use eframe::egui::KeyboardShortcut;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

/// What a menu entry does.
#[derive(Clone, Debug, PartialEq)]
pub enum Pick {
    Do(Action),
    Recent(PathBuf),
    ClearRecent,
    /// The autosave in this file.
    Recover(PathBuf),
    Discard(PathBuf),
    DiscardAll,
    Pane(Pane),
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))] // only read there
#[derive(Clone, Debug)]
pub enum Entry {
    Item { pick: Pick, label: String, key: Option<KeyboardShortcut>, enabled: bool, checked: bool },
    Line,
    Head(String),
    Sub(String, Vec<Entry>),
}

type Menus = Vec<(&'static str, Vec<Entry>)>;

static SHOWN: AtomicBool = AtomicBool::new(false);
static MENUS: Mutex<Menus> = Mutex::new(vec![]);
static PICKED: Mutex<Vec<Pick>> = Mutex::new(vec![]);

/// The room the window's buttons take in full screen, in points.
pub const BUTTONS: (f32, f32) = (80.0, 16.0);

/// Whether the menus are in the system's bar (only on a Mac).
pub fn shown() -> bool {
    SHOWN.load(Ordering::Relaxed)
}

pub fn set(menus: Menus) {
    *MENUS.lock().unwrap() = menus;
}

/// What was chosen since the last call.
pub fn take() -> Vec<Pick> {
    std::mem::take(&mut PICKED.lock().unwrap())
}

#[cfg(not(target_os = "macos"))]
pub fn install(_names: &[&'static str]) {}

#[cfg(not(target_os = "macos"))]
pub fn hide_title(_full_screen: bool) {}

#[cfg(not(target_os = "macos"))]
pub fn buttons(_at: Option<(f32, f32)>) {}


#[cfg(not(target_os = "macos"))]
pub fn overlap() -> f32 {
    0.0
}

#[cfg(target_os = "macos")]
pub use mac::{buttons, hide_title, install, overlap};

#[cfg(target_os = "macos")]
mod mac {
    use super::*;
    use eframe::egui::Key;
    use objc2::rc::Retained;
    use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol, ProtocolObject, Sel};
    use objc2::{AnyThread, DefinedClass, Encode, Encoding, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
    use objc2_app_kit::{NSApplication, NSButton, NSAutoresizingMaskOptions, NSTrackingArea, NSTrackingAreaOptions, NSView, NSWindow, NSWindowButton, NSWindowStyleMask, NSWindowWillExitFullScreenNotification, NSColor, NSControlStateValueOff, NSControlStateValueOn, NSEvent, NSEventModifierFlags, NSMenu, NSMenuDelegate, NSMenuItem};
    use objc2_foundation::{ns_string, NSNotification, NSNotificationCenter, NSPoint, NSRect, NSSize, NSDictionary, NSNumber, NSString, NSUserDefaults};
    use std::cell::{Cell, OnceCell, RefCell};

    type Open = (Retained<NSMenu>, &'static str, Vec<Pick>);

    #[derive(Default)]
    struct State {
        /// Each menu's name and what its open entries do, by their tags.
        menus: RefCell<Vec<Open>>,
    }

    /// Where AppKit wants a selector put (`SEL *`).
    #[repr(transparent)]
    struct SelOut(#[allow(dead_code)] *mut Sel);

    // SAFETY: a pointer to a selector, with nothing else in it.
    unsafe impl Encode for SelOut {
        const ENCODING: Encoding = Encoding::Pointer(&Encoding::Sel);
    }

    define_class!(
        // SAFETY: NSObject has no rules for its subclasses, and there is no Drop.
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[name = "LdpsMenus"]
        #[ivars = State]
        struct Delegate;

        unsafe impl NSObjectProtocol for Delegate {}

        unsafe impl NSMenuDelegate for Delegate {
            #[unsafe(method(menuNeedsUpdate:))]
            fn needs_update(&self, menu: &NSMenu) {
                self.fill(menu);
            }

            /// The app reads its shortcuts itself (they depend on where the
            /// keyboard is): the keys in the menus are only to be seen.
            #[unsafe(method(menuHasKeyEquivalent:forEvent:target:action:))]
            fn has_key(&self, _: &NSMenu, _: &NSEvent, _: *mut *mut AnyObject, _: SelOut) -> bool {
                false
            }
        }

        impl Delegate {
            #[unsafe(method(pick:))]
            fn pick(&self, item: &NSMenuItem) {
                let tag = item.tag() as usize;
                if let Some(p) = self.ivars().menus.borrow().get(tag >> 16).and_then(|m| m.2.get(tag & 0xffff)) {
                    PICKED.lock().unwrap().push(p.clone());
                    crate::single::wake();
                }
            }
        }
    );

    impl Delegate {
        fn fill(&self, menu: &NSMenu) {
            let mut menus = self.ivars().menus.borrow_mut();
            // Submenus are filled with the menu they are in.
            let Some(n) = menus.iter().position(|m| std::ptr::eq(&*m.0, menu)) else { return };
            let name = menus[n].1;
            let entries = MENUS.lock().unwrap().iter().find(|m| m.0 == name).map_or(vec![], |m| m.1.clone());
            menu.removeAllItems();
            let mut picks = vec![];
            self.add(menu, &entries, n, &mut picks);
            menus[n].2 = picks;
        }

        fn add(&self, menu: &NSMenu, entries: &[Entry], n: usize, picks: &mut Vec<Pick>) {
            let mtm = self.mtm();
            for e in entries {
                match e {
                    Entry::Line => menu.addItem(&NSMenuItem::separatorItem(mtm)),
                    Entry::Head(t) => {
                        let it = item(mtm, t, None, "");
                        it.setEnabled(false);
                        menu.addItem(&it);
                    }
                    Entry::Sub(name, list) => {
                        let sub = self.menu(name);
                        self.add(&sub, list, n, picks);
                        let it = item(mtm, name, None, "");
                        it.setSubmenu(Some(&sub));
                        menu.addItem(&it);
                    }
                    Entry::Item { pick, label, key, enabled, checked } => {
                        let (k, mask) = key.and_then(|k| Some((key_text(k.logical_key)?, mask(k)))).unwrap_or((String::new(), NSEventModifierFlags::empty()));
                        let it = item(mtm, label, Some(sel!(pick:)), &k);
                        it.setKeyEquivalentModifierMask(mask);
                        // SAFETY: the delegate has `pick:` and is never freed.
                        unsafe { it.setTarget(Some(self)) };
                        it.setTag((n << 16 | picks.len()) as isize);
                        it.setEnabled(*enabled);
                        it.setState(if *checked { NSControlStateValueOn } else { NSControlStateValueOff });
                        menu.addItem(&it);
                        picks.push(pick.clone());
                    }
                }
            }
        }

        fn menu(&self, name: &str) -> Retained<NSMenu> {
            let menu = NSMenu::initWithTitle(NSMenu::alloc(self.mtm()), &NSString::from_str(name));
            menu.setAutoenablesItems(false);
            menu.setDelegate(Some(ProtocolObject::from_ref(self)));
            menu
        }
    }

    fn item(mtm: MainThreadMarker, title: &str, action: Option<Sel>, key: &str) -> Retained<NSMenuItem> {
        // SAFETY: the actions given are methods taking one object.
        unsafe { NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(mtm), &NSString::from_str(title), action, &NSString::from_str(key)) }
    }

    fn mask(k: KeyboardShortcut) -> NSEventModifierFlags {
        let m = k.modifiers;
        let mut out = NSEventModifierFlags::empty();
        for (on, f) in [
            (m.command || m.mac_cmd, NSEventModifierFlags::Command),
            (m.ctrl, NSEventModifierFlags::Control),
            (m.alt, NSEventModifierFlags::Option),
            (m.shift, NSEventModifierFlags::Shift),
        ] {
            if on {
                out |= f;
            }
        }
        out
    }

    /// The text AppKit names a key by.
    fn key_text(k: Key) -> Option<String> {
        let special = match k {
            Key::ArrowUp => 0xf700,
            Key::ArrowDown => 0xf701,
            Key::ArrowLeft => 0xf702,
            Key::ArrowRight => 0xf703,
            Key::Delete => 0xf728,
            Key::Home => 0xf729,
            Key::End => 0xf72b,
            Key::PageUp => 0xf72c,
            Key::PageDown => 0xf72d,
            Key::Backspace => 0x08,
            Key::Tab => 0x09,
            Key::Enter => 0x0d,
            Key::Escape => 0x1b,
            Key::Space => 0x20,
            _ => 0,
        };
        if special != 0 {
            return char::from_u32(special).map(String::from);
        }
        let name = k.symbol_or_name();
        if let Some(n) = name.strip_prefix('F').and_then(|n| n.parse::<u32>().ok()) {
            return char::from_u32(0xf703 + n).map(String::from);
        }
        (name.chars().count() == 1).then(|| name.to_lowercase())
    }

    thread_local! {
        static DELEGATE: OnceCell<Retained<Delegate>> = const { OnceCell::new() };
    }

    /// Put these menus in the bar, after the program's own.
    pub fn install(names: &[&'static str]) {
        let Some(mtm) = MainThreadMarker::new() else { return };
        let app = NSApplication::sharedApplication(mtm);
        let Some(bar) = app.mainMenu() else { return };
        if shown() {
            return;
        }
        let this = Delegate::alloc(mtm).set_ivars(State::default());
        // SAFETY: NSObject's init.
        let this: Retained<Delegate> = unsafe { msg_send![super(this), init] };
        for &name in names {
            let menu = this.menu(name);
            let it = item(mtm, name, None, "");
            it.setSubmenu(Some(&menu));
            bar.addItem(&it);
            this.ivars().menus.borrow_mut().push((menu, name, vec![]));
        }
        keep_bar();
        DELEGATE.with(|d| _ = d.set(this));
        SHOWN.store(true, Ordering::Relaxed);
    }

    /// Full screen normally hides the menu bar until the pointer is at the top.
    /// This is macOS's own setting for that, here for this program only. As a
    /// default it gives way to what the user chose in System Settings.
    fn keep_bar() {
        let on = NSNumber::new_bool(true);
        let on: &AnyObject = on.as_ref();
        let defaults = NSDictionary::from_slices(&[ns_string!("AppleMenuBarVisibleInFullscreen")], &[on]);
        // SAFETY: a dictionary from text to a number, as it wants.
        unsafe { NSUserDefaults::standardUserDefaults().registerDefaults(&defaults) };
    }

    /// How much of the window's top the menu bar covers, in full screen: on a
    /// screen with a camera in it the window starts below the bar.
    pub fn overlap() -> f32 {
        let Some(mtm) = MainThreadMarker::new() else { return 0.0 };
        let app = NSApplication::sharedApplication(mtm);
        let (true, Some(bar)) = (shown(), app.mainMenu()) else { return 0.0 };
        // Only the full window: AppKit's own ones there have other sizes.
        let windows = app.windows();
        let covered = windows.iter().filter(|w| w.styleMask().contains(NSWindowStyleMask::FullScreen)).filter_map(|w| {
            let (s, w) = (w.screen()?.frame(), w.frame());
            Some(w.origin.y + w.size.height - (s.origin.y + s.size.height - bar.menuBarHeight()))
        });
        covered.fold(0.0, f64::max) as f32
    }

    define_class!(
        // SAFETY: NSView has no rules that this breaks, and there is no Drop.
        #[unsafe(super(NSView))]
        #[thread_kind = MainThreadOnly]
        #[name = "LdpsButtons"]
        #[ivars = Cell<bool>]
        struct Buttons;

        impl Buttons {
            /// The buttons ask this of what they are in: they show their signs
            /// when the pointer is at any of them.
            #[unsafe(method(_mouseInGroup:))]
            fn mouse_in_group(&self, _: *mut AnyObject) -> bool {
                self.ivars().get()
            }

            #[unsafe(method(mouseEntered:))]
            fn entered(&self, _: &NSEvent) {
                self.at(true);
            }

            #[unsafe(method(mouseExited:))]
            fn exited(&self, _: &NSEvent) {
                self.at(false);
            }

            /// egui only knows once the window is small again, and until then
            /// these would be there beside the title bar's.
            #[unsafe(method(leaving:))]
            fn leaving(&self, _: &NSNotification) {
                self.setHidden(true);
            }
        }
    );

    impl Buttons {
        fn at(&self, on: bool) {
            self.ivars().set(on);
            for v in self.subviews() {
                v.setNeedsDisplay(true);
                // They keep their picture until something of theirs changes.
                if let Ok(b) = v.downcast::<NSButton>() {
                    let on = b.isEnabled();
                    b.setEnabled(!on);
                    b.setEnabled(on);
                }
            }
        }

        /// AppKit makes the buttons, so they look and act as in other programs
        /// (the green one has its menu of places for the window).
        fn new(mtm: MainThreadMarker, window: &NSWindow) -> Retained<Buttons> {
            let size = NSSize::new(BUTTONS.0 as f64, BUTTONS.1 as f64);
            let this = Buttons::alloc(mtm).set_ivars(Cell::new(false));
            // SAFETY: NSView's initializer.
            let this: Retained<Buttons> = unsafe { msg_send![super(this), initWithFrame: NSRect::new(NSPoint::ZERO, size)] };
            let style = NSWindowStyleMask::Titled | NSWindowStyleMask::Closable | NSWindowStyleMask::Miniaturizable | NSWindowStyleMask::Resizable;
            let kinds = [(NSWindowButton::CloseButton, Some(sel!(performClose:))), (NSWindowButton::MiniaturizeButton, None), (NSWindowButton::ZoomButton, Some(sel!(toggleFullScreen:)))];
            for (i, (kind, action)) in kinds.into_iter().enumerate() {
                let Some(b) = NSWindow::standardWindowButton_forStyleMask(kind, style, mtm) else { continue };
                b.setAutoresizingMask(NSAutoresizingMaskOptions::empty());
                b.setFrameOrigin(NSPoint::new(3.0 + 23.0 * i as f64, ((size.height - b.frame().size.height) / 2.0).round()));
                b.setEnabled(action.is_some());
                // SAFETY: the window has both methods, and outlives its views.
                unsafe {
                    b.setTarget(Some(window));
                    b.setAction(action);
                }
                this.addSubview(&b);
            }
            let options = NSTrackingAreaOptions::MouseEnteredAndExited | NSTrackingAreaOptions::ActiveAlways | NSTrackingAreaOptions::InVisibleRect;
            // SAFETY: the view has the two methods, and owns the area.
            let area = unsafe { NSTrackingArea::initWithRect_options_owner_userInfo(NSTrackingArea::alloc(), this.bounds(), options, Some(&this), None) };
            this.addTrackingArea(&area);
            // SAFETY: the view has the method; the center drops it with the view.
            unsafe { NSNotificationCenter::defaultCenter().addObserver_selector_name_object(&this, sel!(leaving:), Some(NSWindowWillExitFullScreenNotification), Some(window)) };
            this
        }
    }

    thread_local!(static BUTTONS_VIEW: RefCell<Option<Retained<Buttons>>> = const { RefCell::new(None) });

    /// Show the window's buttons with their top left corner there, in points
    /// from the window's own, or take them away.
    pub fn buttons(at: Option<(f32, f32)>) {
        let Some(mtm) = MainThreadMarker::new() else { return };
        BUTTONS_VIEW.with_borrow_mut(|view| {
            let Some((x, y)) = at else {
                if let Some(v) = view.take() {
                    v.removeFromSuperview();
                }
                return;
            };
            if view.is_none() {
                // The window winit made: AppKit has some of its own.
                let windows = NSApplication::sharedApplication(mtm).windows();
                let Some(w) = windows.iter().find(|w| w.class().name().to_bytes().ends_with(b"WinitWindow")) else { return };
                let Some(content) = w.contentView() else { return };
                let v = Buttons::new(mtm, &w);
                content.addSubview(&v);
                *view = Some(v);
            }
            if let Some(v) = view {
                // winit's view counts from the top.
                v.setFrameOrigin(NSPoint::new(x as f64, y as f64));
            }
        });
    }

    /// In full screen the title bar, with the red, yellow and green buttons,
    /// comes down below the menu bar and covers the window's top row. It is
    /// a window of its own there, which AppKit makes: keep that out of sight
    /// and let clicks through. `buttons` has others in the top row.
    pub fn hide_title(full_screen: bool) {
        let Some(mtm) = MainThreadMarker::new() else { return };
        if !shown() {
            return;
        }
        for w in NSApplication::sharedApplication(mtm).windows() {
            // Watched windows get a longer name ("NSKVONotifying_...").
            if !w.class().name().to_bytes().ends_with(b"NSToolbarFullScreenWindow") || w.ignoresMouseEvents() == full_screen {
                continue;
            }
            // Not its opacity: AppKit sets that each time it comes down.
            if let Some(v) = w.contentView() {
                v.setHidden(full_screen);
            }
            w.setOpaque(!full_screen);
            if full_screen {
                w.setBackgroundColor(Some(&NSColor::clearColor()));
            }
            w.setIgnoresMouseEvents(full_screen);
        }
    }

    #[cfg(test)]
    #[test]
    fn keys_are_named_as_appkit_does() {
        assert_eq!(key_text(Key::S).as_deref(), Some("s"));
        assert_eq!(key_text(Key::Num1).as_deref(), Some("1"));
        assert_eq!(key_text(Key::Slash).as_deref(), Some("/"));
        assert_eq!(key_text(Key::F1).as_deref(), Some("\u{f704}"));
        assert_eq!(key_text(Key::F).as_deref(), Some("f"));
    }
}
