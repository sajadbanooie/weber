//! Positioning: absolute out-of-flow placement, relative offsets,
//! fixed viewport coordinates, z-index paint order + hit-testing.

use ui::Window;

fn find<'a>(
    lb: &'a ui::layout::LayoutBox,
    node: ui::dom::NodeId,
) -> Option<&'a ui::layout::LayoutBox> {
    if lb.node == Some(node) {
        return Some(lb);
    }
    lb.children.iter().find_map(|c| find(c, node))
}

#[test]
fn absolute_is_out_of_flow_and_positioned_in_parent() {
    let mut window = Window::from_html(
        r#"<div id="wrap">
             <div id="abs">float</div>
           </div>
           <div id="next">after</div>
        <style>
          #wrap { position: relative; width: 200px; height: 100px; margin: 10px; background: #eee; }
          #abs { position: absolute; top: 10px; right: 10px; width: 40px; height: 20px; background: red; }
        </style>"#,
    );
    window.pump();
    let layout = window.document().layout_tree((800.0, 600.0)).clone();
    let wrap = window.document().by_id("wrap").unwrap();
    let abs = window.document().by_id("abs").unwrap();
    let next = window.document().by_id("next").unwrap();

    let wrap_b = find(&layout, wrap).unwrap();
    let abs_b = find(&layout, abs).unwrap();
    let next_b = find(&layout, next).unwrap();

    // Positioned against the parent's padding box: right:10 →
    // x = wrap.x + wrap.w - 10 - 40.
    assert_eq!(abs_b.x, wrap_b.x + wrap_b.width - 10.0 - 40.0);
    assert_eq!(abs_b.y, wrap_b.y + 10.0);
    // Out of flow: the next sibling ignores it (wrap's height is
    // fixed, so #next starts right below the wrap, not the abs box).
    assert!(next_b.y >= wrap_b.y + wrap_b.height - 0.5);
}

#[test]
fn relative_offsets_from_static_position_and_keeps_space() {
    let mut window = Window::from_html(
        r#"<div id="base">base</div>
           <div id="rel">shifted</div>
           <div id="after">after</div>
        <style>
          #base { width: 100px; height: 30px; margin: 0; }
          #rel  { position: relative; left: 25px; top: 5px; width: 100px; height: 30px; margin: 0; }
        </style>"#,
    );
    window.pump();
    let layout = window.document().layout_tree((800.0, 600.0)).clone();
    let base = find(&layout, window.document().by_id("base").unwrap()).unwrap();
    let rel = find(&layout, window.document().by_id("rel").unwrap()).unwrap();
    let after = find(&layout, window.document().by_id("after").unwrap()).unwrap();
    eprintln!(
        "base={:?} rel={:?} after={:?}",
        (base.x, base.y, base.height),
        (rel.x, rel.y),
        (after.x, after.y)
    );

    // Offset from where it would have been (below base).
    assert_eq!(rel.x, base.x + 25.0);
    assert_eq!(rel.y, base.y + base.height + 5.0);
    // Space preserved: #after sits below the relative box's ORIGINAL
    // slot, not the shifted one.
    assert_eq!(after.y, base.y + base.height + 30.0);
}

#[test]
fn fixed_positions_against_the_viewport() {
    let mut window = Window::from_html(
        r#"<div id="fx">pinned</div>
        <style>#fx { position: fixed; right: 20px; bottom: 15px; width: 50px; height: 20px; }</style>"#,
    );
    window.pump();
    let layout = window.document().layout_tree((800.0, 600.0)).clone();
    let fx = find(&layout, window.document().by_id("fx").unwrap()).unwrap();
    assert_eq!(fx.x, 800.0 - 20.0 - 50.0);
    assert_eq!(fx.y, 600.0 - 15.0 - 20.0);
}

#[test]
fn z_index_orders_paint_and_hit_testing() {
    // Two overlapping boxes; the DOM-first one has the higher
    // z-index and must paint on top and receive the click.
    let mut window = Window::from_html(
        r#"<div id="under">under</div>
           <div id="over">over</div>
        <style>
          div { width: 100px; height: 60px; margin: 0; }
          #under { background: blue; }
          #over  { background: green; margin-top: -30px; z-index: 5; position: relative; }
        </style>"#,
    );
    window.pump();
    let layout = window.document().layout_tree((800.0, 600.0)).clone();
    // The scene paints children in order; with z-index sorted, the
    // #over box sorts after #under despite DOM order... wait: #under
    // has z auto (0), #over has 5 → over paints last (on top).
    let scene = window.scene().clone();
    let green = scene
        .rects
        .iter()
        .position(|r| r.color == [0.0, 0.5, 0.0, 1.0] || (r.color[1] > 0.4 && r.color[0] < 0.2));
    let blue = scene
        .rects
        .iter()
        .position(|r| r.color[2] > 0.5 && r.color[1] < 0.2);
    assert!(green.is_some() && blue.is_some());
    assert!(
        green.unwrap() > blue.unwrap(),
        "higher z-index paints on top"
    );

    // Hit-test the overlap: #over wins even though #under is first
    // in the DOM.
    let over_box = find(&layout, window.document().by_id("over").unwrap()).unwrap();
    let hit = window.hit_test((over_box.x + 10.0, over_box.y + 5.0));
    assert_eq!(hit, Some(window.document().by_id("over").unwrap()));
}

#[test]
fn hit_testing_prefers_later_siblings_without_z_index() {
    // Plain overlap (negative margin), no z-index: DOM order decides
    // paint, so the later sibling is on top and gets the hit.
    let mut window = Window::from_html(
        r#"<div id="first">a</div><div id="second">b</div>
        <style>
          div { width: 100px; height: 60px; margin: 0; }
          #second { margin-top: -30px; }
        </style>"#,
    );
    window.pump();
    let layout = window.document().layout_tree((800.0, 600.0)).clone();
    let second = find(&layout, window.document().by_id("second").unwrap()).unwrap();
    let hit = window.hit_test((second.x + 10.0, second.y + 5.0));
    assert_eq!(hit, Some(window.document().by_id("second").unwrap()));
}

#[test]
fn text_paints_above_negative_z_children() {
    // CSS 2.1 App E: inline content (layer 5) paints above negative
    // z-index stacking contexts (layer 2) — the container's text must
    // be emitted AFTER the z-index: -1 child.
    let mut window = Window::from_html(
        r#"<div id="box">container text<div id="neg"></div></div>
        <style>
          #box { position: relative; width: 200px; height: 60px; margin: 0; }
          #neg { position: absolute; top: 0; left: 0; width: 200px; height: 40px;
                 background: green; z-index: -1; }
        </style>"#,
    );
    window.pump();
    let scene = window.scene().clone();
    let neg_rect = scene
        .rects
        .iter()
        .position(|r| r.color[1] > 0.4 && r.color[0] < 0.2)
        .expect("neg rect");
    let text_pos = scene
        .texts
        .iter()
        .position(|t| t.content.contains("container text"))
        .expect("container text");
    // Translate both into the global paint order and compare.
    let rect_order = scene
        .order
        .iter()
        .position(|&(k, i)| k == paint::ORDER_RECT && i as usize == neg_rect)
        .unwrap();
    let text_order = scene
        .order
        .iter()
        .position(|&(k, i)| k == paint::ORDER_TEXT && i as usize == text_pos)
        .unwrap();
    assert!(
        text_order > rect_order,
        "text must paint after (above) the negative-z child"
    );
}

#[test]
fn z_indexed_box_covers_earlier_text_in_paint_order() {
    // The scene's global order: the positioned box's background is
    // emitted after the page's text (App E: positioned layer above
    // in-flow inline content).
    let mut window = Window::from_html(
        r#"<p>page text</p><div id="pop"></div>
        <style>
          p { margin: 0; }
          #pop { position: absolute; top: 0; left: 0; width: 100px; height: 30px;
                 background: white; z-index: 10; }
        </style>"#,
    );
    window.pump();
    let scene = window.scene().clone();
    let text_idx = scene
        .texts
        .iter()
        .position(|t| t.content.contains("page text"))
        .unwrap();
    let rect_idx = scene
        .rects
        .iter()
        .position(|r| r.color == [1.0, 1.0, 1.0, 1.0] && r.width == 100.0)
        .unwrap();
    let text_order = scene
        .order
        .iter()
        .position(|&(k, i)| k == paint::ORDER_TEXT && i as usize == text_idx)
        .unwrap();
    let rect_order = scene
        .order
        .iter()
        .position(|&(k, i)| k == paint::ORDER_RECT && i as usize == rect_idx)
        .unwrap();
    assert!(
        rect_order > text_order,
        "the z-index box paints over the text"
    );
}

#[test]
fn absolute_uses_nearest_positioned_padding_box_through_static_wrappers() {
    let mut window = Window::from_html(
        r#"<div style="position:relative; width:500px">
            <div id="anchor" style="position:relative; left:12px; width:240px; height:160px; border:4px solid; padding:8px">
              <div style="display:flex; margin:25px; width:90px; height:70px">
                <div style="width:60px; height:30px">
                  <div id="abs" style="position:absolute; right:10px; bottom:5px; width:50%; height:25%">
                    <div id="child" style="width:100%; height:100%"></div>
                  </div>
                </div>
              </div>
            </div>
           </div>"#,
    );
    window.pump();
    let layout = window.document().layout_tree((800.0, 600.0)).clone();
    let anchor = find(&layout, window.document().by_id("anchor").unwrap()).unwrap();
    let abs = find(&layout, window.document().by_id("abs").unwrap()).unwrap();
    let child = find(&layout, window.document().by_id("child").unwrap()).unwrap();
    assert_eq!(abs.width, (anchor.width - 8.0) / 2.0);
    assert_eq!(abs.height, (anchor.height - 8.0) / 4.0);
    assert_eq!(abs.x + abs.width, anchor.x + anchor.width - 14.0);
    assert_eq!(abs.y + abs.height, anchor.y + anchor.height - 9.0);
    assert_eq!((child.width, child.height), (abs.width, abs.height));
}

#[test]
fn absolute_without_positioned_ancestor_uses_initial_viewport() {
    let mut window = Window::from_html(
        r#"<div style="margin:40px; width:80px; height:60px">
             <span id="abs" style="position:absolute; left:10%; right:20%; top:50%; height:10px"></span>
           </div>"#,
    );
    window.pump();
    let layout = window.document().layout_tree((800.0, 600.0)).clone();
    let abs = find(&layout, window.document().by_id("abs").unwrap()).unwrap();
    assert_eq!((abs.x, abs.y, abs.width), (80.0, 300.0, 560.0));
}

#[test]
fn absolute_preserves_static_axis_and_anchors_nested_descendants() {
    let mut window = Window::from_html(
        r#"<div id="outer" style="position:relative; width:300px; height:200px">
             <div id="wrapper" style="margin-left:40px; width:100px">
               <div id="abs" style="position:absolute; top:20px; width:50%; height:80px">
                 <div style="width:10px">
                   <div id="inner" style="position:absolute; right:0; bottom:0; width:10px; height:10px"></div>
                 </div>
               </div>
             </div>
           </div>"#,
    );
    window.pump();
    let layout = window.document().layout_tree((800.0, 600.0)).clone();
    let outer = find(&layout, window.document().by_id("outer").unwrap()).unwrap();
    let wrapper = find(&layout, window.document().by_id("wrapper").unwrap()).unwrap();
    let abs = find(wrapper, window.document().by_id("abs").unwrap()).unwrap();
    let inner = find(abs, window.document().by_id("inner").unwrap()).unwrap();
    assert_eq!((abs.x, abs.y), (wrapper.x, outer.y + 20.0));
    assert_eq!((inner.x, inner.y), (abs.x + 140.0, abs.y + 70.0));
}

#[test]
fn absolute_crosses_nested_static_inline_blocks_without_moving_with_the_line() {
    let mut window = Window::from_html(
        r#"<div id="anchor" style="position:relative; left:11px; margin:30px; border:4px solid; width:308px; height:208px">
             prefix <span id="atom" style="display:inline-block; width:90px; height:50px">
               <span style="display:inline-block; width:60px; height:40px">
                 <span id="abs" style="position:absolute; right:10%; bottom:5px; width:50%; height:25%">
                   <span id="child" style="display:block; width:100%; height:100%"></span>
                 </span>
               </span>
             </span>
           </div>"#,
    );
    window.pump();
    let layout = window.document().layout_tree((800.0, 600.0)).clone();
    let anchor = find(&layout, window.document().by_id("anchor").unwrap()).unwrap();
    let atom = find(anchor, window.document().by_id("atom").unwrap()).unwrap();
    let abs = find(atom, window.document().by_id("abs").unwrap()).unwrap();
    let child = find(abs, window.document().by_id("child").unwrap()).unwrap();
    assert!(atom.x > anchor.x + 4.0);
    assert_eq!((abs.width, abs.height), (150.0, 50.0));
    assert_eq!((abs.x, abs.y), (anchor.x + 124.0, anchor.y + 149.0));
    assert_eq!(
        (child.x, child.y, child.width, child.height),
        (abs.x, abs.y, abs.width, abs.height)
    );
}

#[test]
fn positioned_inline_block_stops_lookup_and_applies_relative_offset_once() {
    let mut window = Window::from_html(
        r#"<div id="outer" style="position:relative; width:300px; height:200px">
             <span id="anchor" style="display:inline-block; position:relative; left:15px; width:100px; height:60px">
               <span style="display:inline-block; width:20px; height:15px">
                 <span id="abs" style="position:absolute; left:50%; top:25%; width:10px; height:10px"></span>
               </span>
             </span>
           </div>"#,
    );
    window.pump();
    let layout = window.document().layout_tree((800.0, 600.0)).clone();
    let outer = find(&layout, window.document().by_id("outer").unwrap()).unwrap();
    let anchor = find(outer, window.document().by_id("anchor").unwrap()).unwrap();
    let abs = find(anchor, window.document().by_id("abs").unwrap()).unwrap();
    assert_eq!(anchor.x, outer.x + 15.0);
    assert_eq!((abs.x, abs.y), (anchor.x + 50.0, anchor.y + 15.0));
}

#[test]
fn absolute_in_static_inline_block_keeps_auto_axis_and_uses_viewport() {
    let mut window = Window::from_html(
        r#"<div style="margin:40px">prefix
             <span id="atom" style="display:inline-block; width:100px; height:80px">
               <span id="abs" style="position:absolute; top:50%; width:25%; height:10px"></span>
             </span>
           </div>"#,
    );
    window.pump();
    let layout = window.document().layout_tree((800.0, 600.0)).clone();
    let atom = find(&layout, window.document().by_id("atom").unwrap()).unwrap();
    let abs = find(atom, window.document().by_id("abs").unwrap()).unwrap();
    assert_eq!((abs.x, abs.y, abs.width), (atom.x, 300.0, 200.0));
}

#[test]
fn logical_sizes_content_box_and_preferred_ratio_reach_layout() {
    let mut window = Window::from_html(
        r#"<div id="box"></div><div id="ratio"></div>
        <style>
          #box { box-sizing: content-box; inline-size: 100px; block-size: 40px;
                 padding-inline: 5px 10px; border-block: 2px solid red; }
          #ratio { width: 120px; aspect-ratio: 3 / 2; }
        </style>"#,
    );
    window.pump();
    let layout = window.document().layout_tree((800.0, 600.0)).clone();
    let b = find(&layout, window.document().by_id("box").unwrap()).unwrap();
    assert_eq!((b.width, b.height), (115., 44.));
    let r = find(&layout, window.document().by_id("ratio").unwrap()).unwrap();
    assert_eq!((r.width, r.height), (120., 80.));
}
