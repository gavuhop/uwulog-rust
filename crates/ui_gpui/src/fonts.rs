//! Bundled Zed open-source font families (IBM Plex Sans + Lilex, SIL OFL 1.1)
//! registered into GPUI's text system at startup for identical cross-platform typography.

use gpui::App;
use std::borrow::Cow;

const EMBEDDED_FONT_BYTES: &[&[u8]] = &[
    // Zed UI Sans — IBM Plex Sans (Regular, Italic, SemiBold, SemiBoldItalic)
    include_bytes!("../../../assets/fonts/ibm-plex-sans/IBMPlexSans-Regular.ttf"),
    include_bytes!("../../../assets/fonts/ibm-plex-sans/IBMPlexSans-Italic.ttf"),
    include_bytes!("../../../assets/fonts/ibm-plex-sans/IBMPlexSans-SemiBold.ttf"),
    include_bytes!("../../../assets/fonts/ibm-plex-sans/IBMPlexSans-SemiBoldItalic.ttf"),
    // Zed Buffer / Code Monospace — Lilex (Regular, Italic, Bold, BoldItalic)
    include_bytes!("../../../assets/fonts/lilex/Lilex-Regular.ttf"),
    include_bytes!("../../../assets/fonts/lilex/Lilex-Italic.ttf"),
    include_bytes!("../../../assets/fonts/lilex/Lilex-Bold.ttf"),
    include_bytes!("../../../assets/fonts/lilex/Lilex-BoldItalic.ttf"),
];

/// Registers all bundled `IBM Plex Sans` and `Lilex` font faces with GPUI's [`gpui::TextSystem`],
/// matching Zed's `Assets::load_fonts` startup flow.
pub fn load_embedded_fonts(cx: &App) {
    let fonts: Vec<Cow<'static, [u8]>> = EMBEDDED_FONT_BYTES
        .iter()
        .map(|bytes| Cow::Borrowed(*bytes))
        .collect();
    if let Err(err) = cx.text_system().add_fonts(fonts) {
        eprintln!("uwu-ui-gpui: failed to register embedded fonts: {err}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_fonts_are_non_empty_truetype_blobs() {
        assert_eq!(EMBEDDED_FONT_BYTES.len(), 8);
        for blob in EMBEDDED_FONT_BYTES {
            assert!(
                blob.len() > 10_000,
                "Embedded TTF blob unexpectedly small: {} bytes",
                blob.len()
            );
        }
    }
}
