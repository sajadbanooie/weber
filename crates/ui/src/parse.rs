//! HTML parsing via `html5ever`, converted into our native DOM.
//! `<style>` text is collected; `<script src="...">` names are
//! collected in document order (the Window activates them).

use dom::{Document, NodeId};
use html5ever::parse_document;
use html5ever::tendril::TendrilSink;
use markup5ever_rcdom::{Handle, NodeData, RcDom};

pub fn parse_html(html: &str) -> (Document, String, Vec<String>) {
    let rcdom = parse_document(RcDom::default(), Default::default())
        .from_utf8()
        .read_from(&mut html.as_bytes())
        .expect("html5ever parse");

    let mut doc = Document::new();
    let mut css = String::new();
    let mut scripts = Vec::new();
    convert_children(
        &rcdom.document,
        doc.root(),
        &mut doc,
        &mut css,
        &mut scripts,
    );
    (doc, css, scripts)
}

fn convert_children(
    src: &Handle,
    parent: NodeId,
    doc: &mut Document,
    css: &mut String,
    scripts: &mut Vec<String>,
) {
    for child in src.children.borrow().iter() {
        convert_node(child, parent, doc, css, scripts);
    }
}

fn convert_node(
    src: &Handle,
    parent: NodeId,
    doc: &mut Document,
    css: &mut String,
    scripts: &mut Vec<String>,
) {
    match &src.data {
        NodeData::Document => convert_children(src, parent, doc, css, scripts),
        NodeData::Text { contents } => {
            let text = contents.borrow().to_string();
            // Keep whitespace-only text nodes: in an inline flow the
            // whitespace between elements is significant ("<b>a</b>
            // <i>b</i>" renders "a b"). The layout's whitespace
            // collapsing drops runs that produce nothing.
            let node = doc.create_text(text);
            doc.append_child(parent, node);
        }
        NodeData::Element { name, attrs, .. } => {
            let tag = name.local.to_string();
            let node = doc.create_element(&tag);

            for attr in attrs.borrow().iter() {
                let name = attr.name.local.to_string();
                let value = attr.value.to_string();
                doc.set_attribute(node, &name, &value);
            }

            match tag.as_str() {
                // `<style>` contents are CSS, not renderable text.
                "style" => collect_text(src, css),
                // Scripts are Rust registered by name; the window
                // activates `src`s in document order.
                "script" => {
                    if let Some(src) = attrs
                        .borrow()
                        .iter()
                        .find(|a| a.name.local.to_string() == "src")
                    {
                        scripts.push(src.value.to_string());
                    }
                }
                _ => convert_children(src, node, doc, css, scripts),
            }

            doc.append_child(parent, node);
        }
        // Comments, doctypes, processing instructions: not represented.
        _ => {}
    }
}

fn collect_text(src: &Handle, out: &mut String) {
    for child in src.children.borrow().iter() {
        if let NodeData::Text { contents } = &child.data {
            out.push_str(&contents.borrow());
            out.push('\n');
        }
    }
}
