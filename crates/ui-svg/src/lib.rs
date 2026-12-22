//! SVG rendering via [resvg]: the `<svg>` subtree is serialized back
//! to XML, parsed by usvg, and rendered by resvg/tiny-skia into a PNG
//! bitmap at the box's pixel size. Full SVG semantics (paths, groups,
//! transforms, gradients, `use`, masks, paint servers…) come from the
//! library; this module is only the DOM ↔ XML bridge.

use dom::{Document, NodeId};
use style_core::{Color, StyleMap};

/// Does the computed style override this presentation attribute? CSS
/// wins over XML presentation attributes per the cascade.
fn overrides(st: &style_core::ComputedStyle, name: &str) -> bool {
    match name {
        "fill" => st.fill.is_some(),
        "fill-opacity" => st.fill_opacity.is_some(),
        "fill-rule" => st.fill_rule_evenodd.is_some(),
        "stroke" => st.stroke.is_some(),
        "stroke-opacity" => st.stroke_opacity.is_some(),
        "stroke-width" => st.stroke_width.is_some(),
        "color" => true, // computed color always exists
        _ => st.svg_attributes.iter().any(|(key, _)| key == name),
    }
}

/// Serialize a color as an SVG attribute value.
fn color_attr(c: &Color) -> String {
    if c.a == 255 {
        format!("rgb({},{},{})", c.r, c.g, c.b)
    } else {
        format!("rgba({},{},{},{:.3})", c.r, c.g, c.b, c.a as f32 / 255.0)
    }
}

/// Serialize an `<svg>` element (with computed styles merged in as
/// presentation attributes) to standalone XML — the rasterizer's
/// input, and its cache key material.
pub fn serialize_svg(doc: &Document, styles: &StyleMap, node: NodeId) -> String {
    let mut xml = String::new();
    serialize(doc, styles, node, &mut xml);
    xml
}

/// Rasterize serialized svg XML into PNG bytes at the box's pixel
/// size (rounded up). `None` when there's nothing to draw.
pub fn rasterize_xml(xml: &str, width: f32, height: f32) -> Option<Vec<u8>> {
    let opts = usvg::Options::default();
    let tree = usvg::Tree::from_str(xml, &opts).ok()?;
    let size = tree.size();
    if size.width() <= 0.0 || size.height() <= 0.0 {
        return None;
    }
    let (w, h) = (width.max(1.0), height.max(1.0));
    let scale = (w / size.width()).min(h / size.height());
    let (pw, ph) = (
        (size.width() * scale).ceil() as u32,
        (size.height() * scale).ceil() as u32,
    );
    let mut pixmap = tiny_skia::Pixmap::new(pw.max(1), ph.max(1))?;
    let transform = tiny_skia::Transform::from_scale(scale, scale);
    resvg::render(&tree, transform, &mut pixmap.as_mut());

    let data = pixmap.data();
    // Nothing visible → no image item.
    if data.chunks_exact(4).all(|px| px[3] == 0) {
        return None;
    }
    // tiny-skia pixels are premultiplied RGBA; PNG is straight alpha.
    let mut rgba = Vec::with_capacity(data.len());
    for px in data.chunks_exact(4) {
        let (r, g, b, a) = (px[0], px[1], px[2], px[3]);
        if a == 0 {
            rgba.extend_from_slice(&[0, 0, 0, 0]);
        } else {
            let unpremultiply = |c: u8| ((c as u32 * 255 + a as u32 / 2) / a as u32).min(255) as u8;
            rgba.push(unpremultiply(r));
            rgba.push(unpremultiply(g));
            rgba.push(unpremultiply(b));
            rgba.push(a);
        }
    }
    use image::ImageEncoder;
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(&rgba, pw, ph, image::ExtendedColorType::Rgba8)
        .ok()?;
    Some(png)
}

fn write_attribute(out: &mut String, name: &str, value: &str) {
    out.push(' ');
    out.push_str(name);
    out.push_str("=\"");
    for c in value.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(c),
        }
    }
    out.push('"');
}

/// Serialize a DOM subtree back to XML (the `<svg>` element and its
/// descendants). Text nodes are escaped; elements self-close when
/// childless.
fn serialize(doc: &Document, styles: &StyleMap, node: NodeId, out: &mut String) {
    match doc.kind(node) {
        dom::NodeKind::Text(t) => {
            for c in t.chars() {
                match c {
                    '&' => out.push_str("&amp;"),
                    '<' => out.push_str("&lt;"),
                    '>' => out.push_str("&gt;"),
                    _ => out.push(c),
                }
            }
        }
        dom::NodeKind::Element(el) => {
            out.push('<');
            out.push_str(&el.tag);
            for (name, value) in &el.attributes {
                if styles.get(node).is_some_and(|st| overrides(st, name)) {
                    continue; // computed style overrides this attribute
                }
                write_attribute(out, name, value);
            }
            // Computed style → presentation attributes (CSS wins).
            if let Some(st) = styles.get(node) {
                for (name, value) in &st.svg_attributes {
                    write_attribute(out, name, value);
                }
                let write = |out: &mut String, name: &str, value: String| {
                    out.push(' ');
                    out.push_str(name);
                    out.push_str("=\"");
                    out.push_str(&value);
                    out.push('"');
                };
                if let Some(c) = &st.fill {
                    write(out, "fill", color_attr(c));
                }
                if let Some(o) = st.fill_opacity {
                    write(out, "fill-opacity", format!("{o:.3}"));
                }
                if let Some(evenodd) = st.fill_rule_evenodd {
                    write(
                        out,
                        "fill-rule",
                        if evenodd { "evenodd" } else { "nonzero" }.to_string(),
                    );
                }
                if let Some(c) = &st.stroke {
                    write(out, "stroke", color_attr(c));
                }
                if let Some(o) = st.stroke_opacity {
                    write(out, "stroke-opacity", format!("{o:.3}"));
                }
                if let Some(w) = st.stroke_width {
                    write(out, "stroke-width", format!("{w:.2}"));
                }
                write(out, "color", color_attr(&st.color));
            }
            let children = doc.children(node);
            if children.is_empty() {
                out.push_str("/>");
            } else {
                out.push('>');
                for &c in children {
                    serialize(doc, styles, c, out);
                }
                out.push_str("</");
                out.push_str(&el.tag);
                out.push('>');
            }
        }
        _ => {}
    }
}

#[test]
fn css_geometry_and_strokes_replace_attributes_and_render() {
    let mut doc = Document::new();
    let svg = doc.create_element("svg");
    doc.set_attribute(svg, "xmlns", "http://www.w3.org/2000/svg");
    doc.set_attribute(svg, "width", "32");
    doc.set_attribute(svg, "height", "32");
    let circle = doc.create_element("circle");
    doc.append_child(svg, circle);
    doc.set_attribute(circle, "r", "0");
    let mut styles = StyleMap::default();
    style_core::apply_declarations(
        styles.ensure(circle),
        &style_core::parse_declarations(
            "cx: 16px; cy: 16px; r: 8px; stroke: red; stroke-dasharray: 2 3; stroke-linecap: round",
        ),
    );
    let xml = serialize_svg(&doc, &styles, svg);
    assert!(!xml.contains(" r=\"0\""));
    assert!(xml.contains("stroke-linecap=\"round\""));
    assert!(xml.contains("stroke-dasharray=\"2 3\""));
    assert!(rasterize_xml(&xml, 32., 32.).is_some());
}
