# Alcard Files

A keyboard-operated Wayland file manager for the Alcard Shell on Cardputer Zero. Each launch starts two independent panels in the current user's home. Open a specific directory with `alcard-files DIRECTORY`.

| Control | Action |
| --- | --- |
| F/X or Up/Down | Select a row |
| Z/C or Left/Right | Switch panel or open the Settings tab |
| 4 or Enter | Open an item. In selection mode open actions for the marked items. |
| 5 or Space | Show context actions, or mark an item during multiple selection |
| 6 | Paste files queued by Copy or Cut in either panel |
| 7, Tab or F3 | Filter the current directory as you type |
| 8 or Esc | Dismiss the current dialog, leave selection mode, or go to the parent directory. At the filesystem root this closes the window. |

An attached SDL controller maps D-pad directions and A/X/Back/Y/B to the same actions. In a text field, digits and Space enter text. Enter accepts and Esc restores the previous filter and selection.

The context menu offers places, properties, create folder, rename, copy, cut, Trash and confirmed permanent deletion. Settings stores sort order and hidden-file visibility under the XDG configuration directory and opens the desktop Trash for restoration. Copy conflicts offer skip, keep both and, for distinct non-directory items, replace. Transfer work runs in the background with progress and cancellation. Completed items in a batch stay completed. Mounted filesystems are accessible with the logged-in user's permissions.

Opening ordinary documents uses the desktop MIME handler. Open With lists registered applications for the selected type. Opening a local Flatpak bundle, reference or repository asks before handing the file to the Store desktop entry (`alcard-store.desktop`). If it is unavailable, Files explains this and returns to the panel.

## Build

Clone with `git clone --recurse-submodules`. Build on Alpine with Cargo, pkgconf, glib-dev, libxkbcommon-dev and sdl2-dev. Run `cargo test --locked` and `cargo build --release --locked`. Install the release binary under /usr/bin and data/alcard-files.desktop under /usr/share/applications. The pinned Alcard APK recipe performs these steps in its prepared builder.

Original code is GPL-3.0-or-later. The Wayland window and controller integration are adapted from Alcard Settings under the same license. The shared graphics and fonts are provided by the pinned alcairn-libs repository under its respective notices.
