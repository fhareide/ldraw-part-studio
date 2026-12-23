# Updating in place decisions

Part Studio updates itself the way tex2ldraw does: a notice, one click, and it
replaces itself and restarts. Asked 2026-12-22.

| Question | Decision |
| --- | --- |
| When it looks | At start, at most once a day, and on Help > Check for updates. Settings > General > Check for updates turns the one at start off. One plain request to GitHub for the latest release; nothing about the user is sent. |
| What it does unasked | Nothing but look. The download starts on **Update now**, the restart on **Restart now**. **Skip this version** stops the notice for that version. |
| Where it shows | A dialog with the release notes, and a button next to the version at the right of the menu bar. |
| What is trusted | Only files under this repository's `releases/download/`, with the size and SHA-256 GitHub gives. The new `ldps` must also start and give the right version before anything is replaced. |
| The swap | The new version is unpacked in a folder next to the app (`.ldraw-part-studio-update`), so the swap is only renames. The old one is moved into that folder, because a running program can be moved but not overwritten, and is deleted at the next start. If a rename fails, all go back. |
| Virus scanners | On Windows the app reads the zip itself and does not hide the folder: starting `tar.exe` and `attrib +h` is what malware does too, and a user got a virus warning (2026-12-23). The programs carry a name, version, publisher and manifest (`tools/windows_resource.rs`). They are not signed yet. |
| What is replaced | macOS: the app bundle, under the name it has. Windows and Linux: the program, and `ldps`, `README.md` and `LICENSE` where they are still beside it. Nothing else in the folder is touched. |
| Restart | Through the usual "Save changes?" question; Cancel there calls it off. The new version starts after the window has closed, with the same files open. |
| When it can't | A copy built from source, one run from the disk image or from macOS's temporary copy, or a folder that can't be written to: the dialog says why and links to the release page. |
| Signing on macOS | `tools/sign_macos.sh` signs with the project's own certificate when the secrets `MACOS_SIGN_P12` and `MACOS_SIGN_PASSWORD` are there, else ad hoc. One certificate for all versions means macOS keeps the folder permissions the user gave. It does not remove the "unidentified developer" question at the first start; that needs a paid Apple Developer ID. |
