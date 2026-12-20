# Alcard Files

A keyboard-operated Wayland file manager for the Alcard Shell on Cardputer Zero. Each launch starts two independent panels in the current user's home. Open a specific directory with `alcard-files DIRECTORY`.

| Control | Action |
| --- | --- |
| F/X or Up/Down | Select a row |
| Z/C or Left/Right | Switch panel or open the Settings tab |
| 4 or Enter | Open an item. In selection mode open actions for the marked items. |
| 5 or Space | Show context actions, or mark an item during multiple selection |
| 6 | Share the selection or resume a Bluetooth transfer. Paste takes priority when Copy or Cut is pending. |
| 7, Tab or F3 | Filter the current directory as you type |
| 8 or Esc | Dismiss the current dialog, leave selection mode, or go to the parent directory. At the filesystem root this closes the window. |

A gamepad connected through gilrs maps D-pad directions and A/X/Back/Y/B to the same actions. In a text field, digits and Space enter text. Enter accepts and Esc restores the previous filter and selection.

The context menu offers places, properties, create folder, rename, copy, cut, Trash and confirmed permanent deletion. Settings stores sort order and hidden-file visibility under the XDG configuration directory and opens the desktop Trash for restoration. Copy conflicts offer skip, keep both and, for distinct non-directory items, replace. Transfer work runs in the background with progress and cancellation. Completed items in a batch stay completed. Mounted filesystems are accessible with the logged-in user's permissions.

Opening ordinary documents uses the desktop MIME handler. Open With lists registered applications for the selected type. Opening a local Flatpak bundle, reference or repository asks before handing the file to the Store desktop entry (`alcard-store.desktop`). If it is unavailable, Files explains this and returns to the panel.

## File chooser

The Alcard session portal starts a separate Wayland window with `alcard-files --portal-dialog-v1`. This private mode reads one JSON request on stdin and writes a JSON array of byte paths or `null` on stdout. The document portal grants access. This view has no file manager actions, application launcher or storage monitor. Use **7** for live search, **5** to toggle a mark, **4** or Enter to confirm a selection, **6** to open a folder while selecting or edit a save name, and **8** to cancel. Enter and Esc accept and dismiss text input. Overwriting a file and accepting a batch both require confirmation.

## Places and removable devices

Press **Left / Z** on Panel 1 or choose **Places** from either panel. Up and Down select a row. Right / C or Esc closes the drawer. Use **4** to open, **5** for actions, **6** to mount or unmount and **7** to refresh. Device properties include space when reported by the backend. Eject affects the entire drive and needs confirmation. Close files and retry if it is busy.

The drawer lists existing XDG folders, Trash, the filesystem root, local favorites and available devices. Add a folder to favorites from its actions. Use the drawer to rename the label, reorder or remove a bookmark. Files shares the GTK 3 bookmarks file under the XDG configuration directory and preserves non-local entries. Unmounting or disconnecting a device sends affected tabs home and clears a clipboard referring to it.

The Alpine session needs UDisks2, GVfs with MTP and FUSE, and libmtp udev rules. Use a data cable and the Cardputer USB host port. Unlock Android and choose **File transfer**. Open the MTP device, then its storage. Copy files and folders in either direction. For MTP, use Skip or Keep both on conflicts. Cut and overwrite are disabled. A cancelled upload can leave a partial item on the phone. Files does not export the Cardputer as a USB disk.

## Share via Bluetooth

Choose **Share → Bluetooth** from actions, or press **6** (gamepad Share). The menu remains available while the clipboard holds files. Files freezes the selected paths for this transfer. Press **7**, Tab or controller Y to repeat discovery, **5** for details and **4** to select a recipient. If necessary, confirm powering on the adapter or complete pairing. Check the recipient address, attachment names and total size before sending. A recipient needs Bluetooth Object Push (OPP). Some devices require accepting the file on their screen.

Each folder becomes a temporary ZIP including hidden files. ZIP entries use stored mode and need free space in the user cache. Symbolic links, special files and unsupported names stop preparation. Ordinary files are sent in place and should stay unchanged until completion. Closing a prepared batch, cancellation and normal completion remove its temporary archives.

While sending, **4** hides the progress view. Reopen it with **6** or **Bluetooth transfer** in actions. **8** cancels outstanding work. On a transfer error **4** retries that file and **5** skips it. Completed files stay on the receiver. This implementation only sends files.

After confirmation, Files prefers the recipient's advertised RFCOMM channel for Object Push. This can reduce throughput but avoids a controller reset seen on Cardputer Zero during large transfers. If no channel is available or BlueZ reports a failed connection, BlueZ chooses the transport. Once a file starts, only an explicit Retry sends it again.

The Alpine runtime needs BlueZ, a session bus, `bluez-libs` and `bluez-obexd`. The package compiles `vendor/alcairn-libs/rust/crates/alcard-bluetooth/tools/opp-channel.c` with `bluez-dev` and installs the unprivileged SDP helper in `/usr/libexec/alcard/opp-channel`. Without this helper, source builds use BlueZ defaults. The session bus activates the OBEX service on demand. The shared `alcard-bluetooth` crate handles BlueZ and pairing. `alcard-share` owns the archive and queue. With dbus-run-session available, run `cargo test --locked -- --include-ignored` to exercise the Files workflow against simulated system and OBEX services. This does not verify a physical adapter.

## Build

Clone with `git clone --recurse-submodules`. Build on Alpine with Cargo, pkgconf, glib-dev, libxkbcommon-dev and eudev-dev. Run `cargo test --locked` and `cargo build --release --locked`. Install the release binary under /usr/bin and data/alcard-files.desktop under /usr/share/applications. The pinned Alcard APK recipe performs these steps in its prepared builder.

Original code is GPL-3.0-or-later. The Wayland window is adapted from Alcard Settings under the same license. The shared graphics and fonts are provided by the pinned alcairn-libs repository under its respective notices.
