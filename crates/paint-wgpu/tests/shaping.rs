//! Verifies the text pipeline headlessly: shaping + rasterization
//! (everything except the wgpu texture upload, which shares machinery
//! with the rect path). Mirrors WgpuBackend::shape_texts.

use cosmic_text::{Attrs, Buffer, Metrics, Shaping, SwashCache};

#[test]
fn shapes_and_rasterizes_glyphs() {
    let mut font_system = cosmic_text::FontSystem::new();
    let mut swash_cache = SwashCache::new();

    let mut buffer = Buffer::new(&mut font_system, Metrics::new(16.0, 19.2));
    buffer.set_size(&mut font_system, None, None);
    buffer.set_text(
        &mut font_system,
        "clicks: 0 — hi",
        Attrs::new(),
        Shaping::Advanced,
    );
    buffer.shape_until_scroll(&mut font_system, false);

    let mut glyph_count = 0;
    let mut bitmap_count = 0;
    for line in buffer.layout_runs() {
        assert!(line.line_y > 0.0, "line has a baseline offset");
        for glyph in line.glyphs {
            glyph_count += 1;
            let physical = glyph.physical((0.0, line.line_y), 1.0);
            if let Some(img) = swash_cache.get_image(&mut font_system, physical.cache_key) {
                if img.placement.width > 0 && img.placement.height > 0 {
                    bitmap_count += 1;
                    assert!(!img.data.is_empty());
                }
            }
        }
    }
    assert!(glyph_count >= 10, "shaped {glyph_count} glyphs");
    assert!(bitmap_count >= 8, "rasterized {bitmap_count} bitmaps");
}

#[test]
fn counter_text_at_demo_size() {
    let mut font_system = cosmic_text::FontSystem::new();
    let mut swash_cache = SwashCache::new();
    let mut buffer = Buffer::new(&mut font_system, Metrics::new(16.0, 19.2));
    buffer.set_text(&mut font_system, "clicks: 42", Attrs::new(), Shaping::Basic);
    buffer.shape_until_scroll(&mut font_system, false);

    let glyphs: Vec<_> = buffer
        .layout_runs()
        .flat_map(|line| {
            line.glyphs
                .iter()
                .map(|g| g.physical((0.0, line.line_y), 1.0))
                .collect::<Vec<_>>()
        })
        .collect();
    assert_eq!(glyphs.len(), 10);
    let rasterized = glyphs
        .iter()
        .filter(|g| {
            swash_cache
                .get_image(&mut font_system, g.cache_key)
                .as_ref()
                .is_some_and(|img| img.placement.width > 0)
        })
        .count();
    assert_eq!(rasterized, 10);
}
