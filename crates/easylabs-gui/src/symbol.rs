//! The symbol of EasyLabs, as the title bar, the taskbar and the switcher of the system show it.
//!
//! The window sets it itself. The same motif lies beside it as `easylabs.ico`, which the script
//! that makes the package puts into the program, so that the Explorer shows it too.

use egui::IconData;

/// The motif with a clear background.
pub(crate) const PICTURE: &[u8] = include_bytes!("../symbol/easylabs.png");

/// The symbol for the window; none if the picture cannot be read, because a window without its
/// symbol is better than no window.
pub fn window_symbol() -> Option<IconData> {
    eframe::icon_data::from_png_bytes(PICTURE).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The sizes Windows asks for: lists and the title bar, the taskbar and the desktop, each
    /// also on a screen whose contents are enlarged.
    const SIZES: [u16; 7] = [16, 20, 24, 32, 48, 64, 256];

    #[test]
    fn the_window_has_a_symbol_with_a_clear_background() {
        let symbol = window_symbol().expect("the picture can be read");
        assert_eq!((symbol.width, symbol.height), (256, 256));
        let clear = |x: usize, y: usize| symbol.rgba[4 * (256 * y + x) + 3] == 0;
        assert!(clear(0, 0) && clear(255, 0) && clear(0, 255) && clear(255, 255));
        assert!(!clear(128, 128), "there is something in the middle");
    }

    /// An `.ico` file begins with 0, 1 and the number of its pictures, each in two bytes; every
    /// picture follows with 16 bytes, the first of them its width, where 0 stands for 256.
    #[test]
    fn the_symbol_of_the_program_has_every_size_windows_asks_for() {
        let file: &[u8] = include_bytes!("../symbol/easylabs.ico");
        assert_eq!(file[..4], [0, 0, 1, 0]);
        let count = usize::from(u16::from_le_bytes([file[4], file[5]]));
        let sizes: Vec<u16> = (0..count)
            .map(|at| match file[6 + 16 * at] {
                0 => 256,
                width => u16::from(width),
            })
            .collect();
        for size in SIZES {
            assert!(sizes.contains(&size), "{size} is missing in {sizes:?}");
        }
    }
}
