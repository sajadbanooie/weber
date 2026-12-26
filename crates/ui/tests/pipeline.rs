//! End-to-end pipeline test: HTML in, Scene out.

mod common;

use ui::Document as Ui;

const HTML: &str = r#"
<div id="main">
  <div id="box"></div>
</div>
<style>
  #main { margin: 10px; padding: 20px; background: #f4f4ff; }
  #box  { width: 100px; height: 50px; background: orange; }
</style>
"#;

#[test]
fn pipeline_produces_expected_boxes() {
    let mut ui = Ui::from_html(HTML);
    let scene = ui.scene((800.0, 600.0));

    // Two colored rects: #main (lavender-ish) and #box (orange).
    assert_eq!(scene.rects.len(), 2);

    let main = &scene.rects[0];
    let bg = [main.color[0], main.color[1], main.color[2]];
    assert_eq!(bg, [0xf4 as f32 / 255.0, 0xf4 as f32 / 255.0, 1.0]);
    // html5ever synthesizes <body>, which carries an 8px UA margin:
    // x = 8 (body) + 10 (#main). Width is `auto`, so #main stretches
    // to the viewport: 800 - 8 - 8 (body margins) - 20 (#main margins).
    assert_eq!((main.x, main.y), (18.0, 10.0));
    assert_eq!((main.width, main.height), (764.0, 90.0));

    let bx = &scene.rects[1];
    // #box sits inside #main's padding.
    assert_eq!((bx.x, bx.y), (38.0, 30.0));
    assert_eq!((bx.width, bx.height), (100.0, 50.0));
    assert!(bx.color[0] > 0.9 && bx.color[1] > 0.5 && bx.color[2] < 0.1);
}

#[test]
fn mutation_marks_dirty_and_restyles() {
    let mut ui = Ui::from_html(HTML);
    let before = ui.scene((800.0, 600.0)).rects.len();

    let el = ui.by_id("box").expect("#box exists");
    ui.set_attribute(el, "style", "display: none;");

    let after = ui.scene((800.0, 600.0)).rects.len();
    assert_eq!(before, 2);
    assert_eq!(after, 1, "display:none removes the box from paint");
}

#[test]
fn hit_test_targets_deepest_element() {
    let mut ui = Ui::from_html(HTML);
    let viewport = (800.0, 600.0);
    let main = ui.by_id("main").unwrap();
    let bx = ui.by_id("box").unwrap();

    // Center of #box: (38+50, 30+25).
    assert_eq!(ui.hit_test((88.0, 55.0), viewport), Some(bx));
    // Inside #main but outside #box.
    assert_eq!(ui.hit_test((500.0, 20.0), viewport), Some(main));
    // Outside #main entirely: hits the synthesized <body>.
    let hit = ui.hit_test((5.0, 500.0), viewport);
    assert_ne!(hit, Some(main));
    assert_ne!(hit, Some(bx));
}

#[test]
fn hit_test_resolves_text_to_parent_element() {
    let html = r#"<div id="wrap"><p id="para">hello there</p></div>"#;
    let mut ui = Ui::from_html(html);
    let viewport = (800.0, 600.0);
    let para = ui.by_id("para").unwrap();

    // The text run lives inside the <p>; clicking its glyphs must
    // still target the <p> element, not the anonymous text node.
    let hit = ui.hit_test((20.0, 20.0), viewport);
    assert_eq!(hit, Some(para));
}

#[test]
fn borders_map_to_rect_items_and_expand_boxes() {
    let html = r#"<div id="main"><div id="box"></div></div>
    <style>
      #main { margin: 10px; background: white; border: 1px solid #ff0000; border-radius: 4px; }
      #box  { width: 100px; height: 50px; background: gray; }
    </style>"#;
    let mut ui = Ui::from_html(html);
    let scene = ui.scene((800.0, 600.0));

    let main = scene
        .rects
        .iter()
        .find(|r| (r.width - 764.0).abs() < 0.01)
        .expect("#main box");
    assert_eq!(main.border_width, 1.0);
    assert_eq!(main.radius, [4.0; 4]);
    assert!(main.border_color[0][0] > 0.99 && main.border_color[0][1] < 0.01);

    // #box has explicit dimensions and its own border-free rect.
    let bx = scene
        .rects
        .iter()
        .find(|r| (r.width - 100.0).abs() < 0.01 && r.border_width == 0.0)
        .expect("#box box");
    assert_eq!((bx.width, bx.height), (100.0, 50.0));
}

/// The demo's 8x8 PNG asset — real, decodable bytes.
fn tiny_png() -> Vec<u8> {
    include_bytes!("../../../examples/demo/assets/logo.png").to_vec()
}

#[test]
fn img_uses_intrinsic_size_and_emits_image_item() {
    let html = r#"<img id="pic" src="pic">"#;
    let mut ui = Ui::from_html(html);
    ui.provide_image("pic", tiny_png());
    let scene = ui.scene((800.0, 600.0));

    assert_eq!(scene.images.len(), 1);
    let img = &scene.images[0];
    assert_eq!((img.width, img.height), (8.0, 8.0), "intrinsic size");
}

#[test]
fn img_css_size_overrides_intrinsic() {
    let html = r#"<img id="pic" src="pic" style="width: 40px; height: 20px;">"#;
    let mut ui = Ui::from_html(html);
    ui.provide_image("pic", tiny_png());
    let scene = ui.scene((800.0, 600.0));
    assert_eq!(
        (scene.images[0].width, scene.images[0].height),
        (40.0, 20.0)
    );
}

#[test]
fn per_corner_radius_and_per_side_colors_reach_scene() {
    let html = r#"<div id="box"></div>
    <style>
      #box { width: 100px; height: 50px; background: white;
             border: 2px solid; border-radius: 4px 8px 12px 16px;
             border-color: red blue green yellow; }
    </style>"#;
    let mut ui = Ui::from_html(html);
    let scene = ui.scene((800.0, 600.0));
    let rect = scene.rects.iter().find(|r| r.border_width > 0.0).unwrap();
    assert_eq!(rect.radius, [4.0, 8.0, 12.0, 16.0]);
    assert!(
        rect.border_color[0][0] > 0.99 && rect.border_color[0][1] < 0.01,
        "top red"
    );
    assert!(rect.border_color[1][2] > 0.99, "right blue");
    assert!(rect.border_color[2][1] > 0.5, "bottom green");
    assert!(
        rect.border_color[3][0] > 0.99 && rect.border_color[3][1] > 0.9,
        "left yellow"
    );
}

#[test]
fn calc_evaluates_in_box_geometry() {
    let html = r#"<div id="box"></div>
    <style>
      #box { margin: calc(10px + 5px); width: calc(50px + 10px); height: 40px;
             background: white; }
    </style>"#;
    let mut ui = Ui::from_html(html);
    let scene = ui.scene((800.0, 600.0));
    let rect = scene.rects.iter().find(|r| r.width > 0.0).unwrap();
    assert_eq!(rect.x, 8.0 + 15.0, "body margin + calc margin");
    assert_eq!(rect.width, 60.0);
    assert_eq!(rect.height, 40.0);
}

#[test]
fn text_wraps_within_its_container() {
    // Long text inside the narrow box wraps into multiple line boxes.
    let html = r#"<div id="box">the quick brown fox jumps over the lazy dog and keeps running far away</div>
    <style>#box { width: 120px; background: white; }</style>"#;
    let mut ui = Ui::from_html(html);
    let layout = ui.layout_tree((800.0, 600.0)).clone();

    // Find the text leaf: it has children (line run boxes).
    fn find_text_leaf(lb: &ui::layout::LayoutBox) -> Option<&ui::layout::LayoutBox> {
        if !lb.children.is_empty() && lb.children.iter().all(|c| c.text.is_some()) {
            return Some(lb);
        }
        lb.children.iter().find_map(find_text_leaf)
    }
    let leaf = find_text_leaf(&layout).expect("a wrapped text leaf");
    assert!(
        leaf.children.len() > 1,
        "wrapped into {} lines",
        leaf.children.len()
    );
    // Line runs stack vertically and stay within the box width.
    let ys: Vec<f32> = leaf.children.iter().map(|r| r.y).collect();
    for w in leaf.children.iter() {
        assert!(w.x >= leaf.x - 0.5 && w.x + w.width <= leaf.x + 120.0 + 0.5);
    }
    let mut sorted = ys.clone();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
    assert_eq!(ys, sorted, "lines stacked top to bottom");
}

#[test]
fn runs_carry_source_for_hit_testing() {
    let html = r#"<p id="para">hello wrapped world of text</p>
    <style>#para { width: 80px; }</style>"#;
    let mut ui = Ui::from_html(html);
    let viewport = (800.0, 600.0);
    let para = ui.by_id("para").unwrap();
    // Clicking anywhere on the wrapped text resolves to the <p>.
    // (The <p> sits at x=16: body margin 8 + the <p> UA margin 8.)
    let hit = ui.hit_test((20.0, 15.0), viewport);
    assert_eq!(hit, Some(para));
}

#[test]
fn font_weight_changes_measurement() {
    common::fixture_fonts();
    let html = r#"<div id="n">Weight</div><div id="b">Weight</div>
    <style>
      #n, #b { font-family: "Weber Fixture"; }
      #n { font-weight: 400; }
      #b { font-weight: 700; }
    </style>"#;
    let mut ui = Ui::from_html(html);
    let layout = ui.layout_tree((800.0, 600.0)).clone();
    fn text_width(lb: &ui::layout::LayoutBox) -> f32 {
        if lb.text.is_some() {
            return lb.width;
        }
        lb.children.iter().map(text_width).sum()
    }
    let normal = find_by_id(&layout, ui.dom(), "n")
        .map(text_width)
        .unwrap_or(0.0);
    let bold = find_by_id(&layout, ui.dom(), "b")
        .map(text_width)
        .unwrap_or(0.0);
    assert!(
        bold > normal,
        "bold ({bold}) measures wider than normal ({normal})"
    );

    fn find_by_id<'a>(
        lb: &'a ui::layout::LayoutBox,
        doc: &ui::dom::Document,
        id: &str,
    ) -> Option<&'a ui::layout::LayoutBox> {
        if lb
            .node
            .is_some_and(|n| doc.element(n).and_then(|el| el.attr("id")) == Some(id))
        {
            return Some(lb);
        }
        lb.children.iter().find_map(|c| find_by_id(c, doc, id))
    }
}

#[test]
fn line_height_sets_box_geometry() {
    // 40px line-height on 16px text: the text leaf is 40px tall.
    let html = r#"<p id="p">line</p>
    <style>#p { line-height: 40px; font-size: 16px; margin: 0; }</style>"#;
    let mut ui = Ui::from_html(html);
    let layout = ui.layout_tree((800.0, 600.0)).clone();
    fn leaf_height(lb: &ui::layout::LayoutBox) -> f32 {
        if !lb.children.is_empty() && lb.children.iter().all(|c| c.text.is_some()) {
            return lb.height;
        }
        lb.children
            .iter()
            .map(leaf_height)
            .find(|&h| h > 0.0)
            .unwrap_or(0.0)
    }
    assert_eq!(leaf_height(&layout), 40.0);
}

#[test]
fn text_align_positions_runs() {
    let text = "hello";
    let left = format!(
        r#"<p id="p">{text}</p><style>#p {{ width: 300px; text-align: left; margin: 0; }}</style>"#
    );
    let right = format!(
        r#"<p id="p">{text}</p><style>#p {{ width: 300px; text-align: right; margin: 0; }}</style>"#
    );
    let run_x = |html: &str| {
        let mut ui = Ui::from_html(html);
        let layout = ui.layout_tree((800.0, 600.0)).clone();
        fn first_run(lb: &ui::layout::LayoutBox) -> Option<f32> {
            if lb.text.is_some() {
                return Some(lb.x);
            }
            lb.children.iter().find_map(first_run)
        }
        first_run(&layout).unwrap()
    };
    let lx = run_x(&left);
    let rx = run_x(&right);
    assert!(
        rx > lx + 100.0,
        "right-aligned run sits far right: {lx} vs {rx}"
    );
}

#[test]
fn font_properties_inherit() {
    let html = r#"<div id="outer"><p id="inner">text</p></div>
    <style>
      #outer { font-weight: 700; line-height: 30px; font-family: serif; }
    </style>"#;
    let mut ui = Ui::from_html(html);
    let layout = ui.layout_tree((800.0, 600.0)).clone();
    fn run_font(lb: &ui::layout::LayoutBox) -> Option<&ui::layout::TextRun> {
        if lb.text.is_some() {
            return lb.text.as_ref();
        }
        lb.children.iter().find_map(run_font)
    }
    let run = run_font(&layout).unwrap();
    assert_eq!(run.font.weight, 700, "weight inherited");
    assert_eq!(run.font.line_height, Some(30.0), "line-height inherited");
    assert_eq!(run.font.family, "serif", "family inherited");
}

#[test]
fn direct_control_alignment() {
    let mut ui = Ui::from_html(
        r#"<div style="display:flex;align-items:center;height:100px"><button>Save</button><label>Name</label></div>
    <style>body{margin:0}button,label{height:60px}</style>"#,
    );
    let scene = ui.scene((500., 300.));
    assert_eq!(scene.texts.len(), 2);
    for text in &scene.texts {
        assert!(
            (text.y - 40.0).abs() <= 1.0,
            "{} at {}",
            text.content,
            text.y
        );
    }
}

#[test]
fn metadata_is_hidden_by_default_and_can_be_restyled() {
    let mut ui = Ui::from_html("<head id=h><title id=t>Metadata</title></head><body>Body</body>");
    let vp = (400., 200.);
    let h = ui.by_id("h").unwrap();
    let t = ui.by_id("t").unwrap();
    assert_eq!(ui.scene(vp).texts.len(), 1);
    ui.set_attribute(t, "style", "display:block");
    assert_eq!(ui.scene(vp).texts.len(), 1, "head hides its subtree");
    ui.set_attribute(t, "style", "");
    ui.set_attribute(h, "style", "display:block");
    assert_eq!(ui.scene(vp).texts[0].content, "Body");
    ui.set_attribute(t, "style", "display:block");
    assert_eq!(ui.scene(vp).texts[0].content, "Metadata");
}

#[test]
fn percentage_image_dimensions_transfer_natural_ratio() {
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgba8(20, 10)
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    for parent in ["block", "flex", "grid"] {
        for (css, expected) in [
            ("width:50%", (100., 50.)),
            ("height:50%", (80., 40.)),
            ("width:50%;height:50%", (100., 40.)),
            ("display:block;width:50%", (100., 50.)),
            ("display:block;height:50%", (80., 40.)),
        ] {
            let mut ui = Ui::from_html(&format!(
                r#"<div style="display:{parent};width:200px;height:80px"><img src="pic" style="{css}"></div>"#
            ));
            ui.provide_image("pic", png.get_ref().clone());
            let scene = ui.scene((500., 300.));
            let img = &scene.images[0];
            assert_eq!((img.width, img.height), expected, "{parent} {css}");
        }
    }
}

#[test]
fn image_percentage_height_in_auto_block_uses_natural_ratio() {
    for display in ["inline", "block"] {
        let mut ui = Ui::from_html(&format!(
            r#"<div style="width:200px"><img src="pic" width="25%" height="50%" style="display:{display}"></div>"#
        ));
        ui.provide_image("pic", tiny_png());
        let scene = ui.scene((500., 300.));
        let img = &scene.images[0];
        assert_eq!((img.width, img.height), (50., 50.), "{display}");
    }
}

#[test]
fn line_height_normal_follows_the_elements_font_size() {
    let mut ui = Ui::from_html(
        r#"<div id="p">line</div>
        <style>
          body { margin: 0; line-height: 30px; }
          #p { font-size: 13px; line-height: normal; }
        </style>"#,
    );
    let layout = ui.layout_tree((800.0, 600.0)).clone();
    fn text_box(lb: &ui::layout::LayoutBox) -> Option<&ui::layout::LayoutBox> {
        if lb.text.is_some() {
            return Some(lb);
        }
        lb.children.iter().find_map(text_box)
    }
    let run = text_box(&layout).expect("text run");
    assert_eq!(run.text.as_ref().unwrap().font.line_height, None);
    assert!(
        (run.height - 13.0 * 1.2).abs() < 0.1,
        "normal leading follows 13px font, not inherited 30px: {}",
        run.height
    );
}
