//! Files opened from Finder on a Mac: a double-click, Open With, a drop on the
//! Dock icon. macOS does not start the program again with the file as an
//! argument; it sends the program in the Dock an "open these files" message,
//! also at the first start. winit's application delegate does not take that
//! message ("cannot open files in the LDraw file format"), so the method for
//! it is added to the delegate before the start is complete.

use std::path::PathBuf;
use std::sync::Mutex;

static FILES: Mutex<Vec<PathBuf>> = Mutex::new(vec![]);

/// The files opened since the last call.
pub fn take() -> Vec<PathBuf> {
    std::mem::take(&mut FILES.lock().unwrap())
}

#[cfg(not(target_os = "macos"))]
pub fn watch() {}

/// Call before the window's event loop starts.
#[cfg(target_os = "macos")]
pub fn watch() {
    use objc2_foundation::{NSNotificationCenter, NSString};
    let block = block2::RcBlock::new(|_| add_to_delegate());
    let name = NSString::from_str("NSApplicationWillFinishLaunchingNotification");
    // SAFETY: no object or queue is named, so the block runs where the
    // notification is posted: the main thread. It captures nothing.
    let observer = unsafe { NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(Some(&name), None, None, &block) };
    // Watched for as long as the program runs.
    std::mem::forget(observer);
}

#[cfg(target_os = "macos")]
fn add_to_delegate() {
    use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
    use objc2::{ffi, msg_send, rc::Retained, sel};
    type OpenUrls = unsafe extern "C-unwind" fn(&AnyObject, Sel, &AnyObject, &objc2_foundation::NSArray<objc2_foundation::NSURL>);
    let Some(app) = AnyClass::get(c"NSApplication") else { return };
    // SAFETY: on the main thread, with the methods' own types; the added
    // method has the signature its type string says (v@:@@).
    unsafe {
        let app: Option<Retained<AnyObject>> = msg_send![app, sharedApplication];
        let Some(app) = app else { return };
        let delegate: Option<Retained<AnyObject>> = msg_send![&*app, delegate];
        let Some(delegate) = delegate else { return };
        let imp = std::mem::transmute::<OpenUrls, Imp>(open_urls);
        let class = std::ptr::from_ref(delegate.class()).cast_mut();
        // Does nothing if a later winit has the method itself.
        ffi::class_addMethod(class, sel!(application:openURLs:), imp, c"v@:@@".as_ptr());
        // Set again, so AppKit asks it anew what it can do.
        let _: () = msg_send![&*app, setDelegate: &*delegate];
    }
}

#[cfg(target_os = "macos")]
unsafe extern "C-unwind" fn open_urls(
    _this: &objc2::runtime::AnyObject,
    _cmd: objc2::runtime::Sel,
    _app: &objc2::runtime::AnyObject,
    urls: &objc2_foundation::NSArray<objc2_foundation::NSURL>,
) {
    let files = urls.iter().filter(|u| u.isFileURL()).filter_map(|u| u.path()).map(|p| PathBuf::from(p.to_string()));
    FILES.lock().unwrap().extend(files);
    crate::single::wake();
}
