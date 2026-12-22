#[test]
fn trailing_space_carets() {
    for (text, width, label) in [
        ("ab ", None, "rich single line"),
        ("ab ", Some(300.0), "rich wide"),
    ] {
        let spans = [layout::shaper::RichSpan {
            text,
            font: Default::default(),
            size: 16.0,
        }];
        let shaped = layout::shaper::shape_rich(&spans, width, style_core::TextAlign::Left);
        for line in &shaped.lines {
            for run in &line.runs {
                println!("{label} {:?} carets={:?}", run.content, run.carets);
            }
        }
    }
    // Flow path with a trailing space.
    let items = [layout::shaper::FlowItem::Text {
        span: 0,
        text: "ab ",
        font: Default::default(),
        size: 16.0,
        vshift: layout::shaper::VShift::Fixed(0.0),
    }];
    let shaped = layout::shaper::shape_flow(&items, Some(300.0), style_core::TextAlign::Left);
    for line in &shaped.lines {
        for run in &line.runs {
            println!("flow {:?} carets={:?}", run.content, run.carets);
        }
    }
}
