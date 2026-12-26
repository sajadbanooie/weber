use ui::{Event, Window};

fn showcase() -> Window {
    let mut window = Window::from_html(include_str!("../../layout-showcase.html"));
    widgets::register_all(&mut window);

    let slides = window.document().by_id("slides").expect("slide tabs");
    window.add_event_listener(slides, move |window, dispatch| {
        let Event::KeyDown(key) = &dispatch.event else {
            return;
        };
        if key.target != Some(slides) {
            return;
        }
        let doc = window.document();
        let count = doc
            .dom()
            .children(slides)
            .iter()
            .filter(|&&node| doc.dom().element(node).is_some_and(|el| el.tag == "ui-tab"))
            .count();
        let selected = doc
            .dom()
            .element(slides)
            .and_then(|el| el.attr("selected"))
            .and_then(|value| value.parse::<usize>().ok())
            .unwrap_or(0);
        let next = match key.key.as_str() {
            "ArrowLeft" => selected.saturating_sub(1),
            "ArrowRight" => (selected + 1).min(count.saturating_sub(1)),
            "Home" => 0,
            "End" => count.saturating_sub(1),
            _ => return,
        };
        dispatch.prevent_default();
        if selected != next {
            window.set_attribute(slides, "selected", &next.to_string());
        }
    });
    window
}

fn main() {
    app::run(
        showcase(),
        app::RunConfig::default()
            .title("Weber Layout Studio")
            .initial_size(1120, 720)
            .min_size(360, 520),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use paint_wgpu::WgpuBackend;
    use ui::layout::LayoutBox;
    use ui::paint::PaintBackend;
    use ui::{KeyData, KeyLocation, Modifiers, MouseButton, MouseData, NodeId};

    const WIDTH: u32 = 1120;
    const HEIGHT: u32 = 720;

    fn at_desktop_size() -> Window {
        let mut window = showcase();
        window.set_viewport(WIDTH as f32, HEIGHT as f32);
        window.pump();
        window
    }

    fn find_box(root: &LayoutBox, node: NodeId) -> Option<&LayoutBox> {
        if root.node == Some(node) {
            return Some(root);
        }
        root.children.iter().find_map(|child| find_box(child, node))
    }

    fn layout_box(window: &mut Window, id: &str) -> LayoutBox {
        let viewport = window.viewport();
        let doc = window.document();
        let node = doc.by_id(id).expect(id);
        find_box(doc.layout_tree(viewport), node).expect(id).clone()
    }

    fn select(window: &mut Window, index: usize) {
        let slides = window.document().by_id("slides").unwrap();
        window.set_attribute(slides, "selected", &index.to_string());
        window.pump();
    }

    fn mouse(target: Option<NodeId>, x: f32, y: f32, buttons: u16) -> MouseData {
        MouseData {
            target,
            x,
            y,
            button: MouseButton::Left,
            buttons,
            modifiers: Modifiers::NONE,
            detail: 1,
            related_target: None,
        }
    }

    #[test]
    fn slide_navigation_works_with_mouse_and_keyboard() {
        let mut window = at_desktop_size();
        let doc = window.document();
        let slides = doc.by_id("slides").unwrap();
        let root = doc.dom().shadow_root(slides).unwrap();
        let headers = doc.dom().children(root)[0];
        let flex_tab = doc.dom().children(headers)[1];
        let b = find_box(doc.layout_tree((WIDTH as f32, HEIGHT as f32)), flex_tab).unwrap();
        let point = (b.x + b.width / 2., b.y + b.height / 2.);
        let target = window.hit_test(point);
        window.dispatch(Event::Click(mouse(target, point.0, point.1, 0)));
        window.pump();
        layout_box(&mut window, "flex-slide");

        assert!(window.focus(slides));
        window.dispatch(Event::KeyDown(KeyData {
            target: Some(slides),
            key: "End".into(),
            code: "End".into(),
            location: KeyLocation::Standard,
            modifiers: Modifiers::NONE,
            repeat: false,
        }));
        window.pump();
        layout_box(&mut window, "split-slide");
        let viewport = window.viewport();
        let doc = window.document();
        let grid = doc.by_id("grid-slide").unwrap();
        assert!(find_box(doc.layout_tree(viewport), grid).is_none());
    }

    #[test]
    fn grid_tracks_span_and_reflow_below_the_breakpoint() {
        let mut window = at_desktop_size();
        for width in [WIDTH, 380] {
            window.set_viewport(width as f32, HEIGHT as f32);
            window.pump();
            let copy = layout_box(&mut window, "grid-copy");
            let stage = layout_box(&mut window, "grid-stage");
            let lead = layout_box(&mut window, "grid-lead");
            let rail = layout_box(&mut window, "grid-rail");
            let extra = layout_box(&mut window, "grid-extra");

            assert!((lead.width - rail.width * 2.).abs() <= 2.);
            assert_eq!(rail.x - (lead.x + lead.width), 12.);
            assert_eq!(lead.height, 276.);
            assert_eq!(extra.y - (rail.y + rail.height), 12.);
            assert_eq!(extra.x, rail.x);
            if width == WIDTH {
                assert!(stage.x >= copy.x + copy.width + 35.);
            } else {
                assert_eq!(stage.x, copy.x);
                assert!(stage.y >= copy.y + copy.height + 19.);
            }
        }
    }

    #[test]
    fn flex_wraps_and_inline_copy_gains_lines_at_narrow_width() {
        let mut window = at_desktop_size();
        select(&mut window, 1);
        let first = layout_box(&mut window, "flex-first");
        let second = layout_box(&mut window, "flex-second");
        assert_eq!(first.y, layout_box(&mut window, "flex-last").y);
        assert!(first.width > second.width);
        assert_eq!(second.x - (first.x + first.width), 12.);
        window.set_viewport(380., HEIGHT as f32);
        window.pump();
        let first = layout_box(&mut window, "flex-first");
        assert!(layout_box(&mut window, "flex-last").y > first.y);

        select(&mut window, 2);
        let narrow = layout_box(&mut window, "flow-measure");
        window.set_viewport(WIDTH as f32, HEIGHT as f32);
        window.pump();
        let wide = layout_box(&mut window, "flow-measure");
        assert_eq!(wide.width, 310.);
        assert!(narrow.width < wide.width && narrow.height > wide.height);
    }

    #[test]
    fn grid_clipping_and_split_panes_paint_at_expected_pixels() {
        let mut window = at_desktop_size();
        let mut gpu = WgpuBackend::new_headless(WIDTH, HEIGHT);
        let pixel = |pixels: &[u8], x: f32, y: f32| -> [u8; 4] {
            let index = (y as usize * WIDTH as usize + x as usize) * 4;
            pixels[index..index + 4].try_into().unwrap()
        };
        let lead = layout_box(&mut window, "grid-lead");
        let rail = layout_box(&mut window, "grid-rail");
        let extra = layout_box(&mut window, "grid-extra");
        gpu.present(window.scene());
        let pixels = gpu.read_pixels();
        assert_eq!(
            pixel(&pixels, lead.x + 8., lead.y + 8.),
            [183, 220, 155, 255]
        );
        assert_eq!(
            pixel(&pixels, rail.x + 8., rail.y + 8.),
            [243, 203, 115, 255]
        );
        assert_eq!(
            pixel(&pixels, extra.x + 8., extra.y + 8.),
            [169, 202, 217, 255]
        );
        assert_eq!(pixel(&pixels, rail.x - 6., rail.y + 8.), [23, 45, 40, 255]);

        select(&mut window, 3);
        let frame = layout_box(&mut window, "position-viewport");
        let orbit = layout_box(&mut window, "position-orbit");
        let badge = layout_box(&mut window, "position-badge");
        let right = frame.x + frame.width;
        let bottom = frame.y + frame.height;
        assert_eq!(badge.y - frame.y, 16.);
        assert_eq!(right - (badge.x + badge.width), 16.);
        assert_eq!(orbit.x + orbit.width - right, 24.);
        assert_eq!(orbit.y + orbit.height - bottom, 24.);
        gpu.present(window.scene());
        let pixels = gpu.read_pixels();
        assert_eq!(
            pixel(&pixels, right - 4., bottom - 4.),
            [169, 202, 217, 255]
        );
        assert_eq!(pixel(&pixels, right + 4., bottom - 4.), [23, 45, 40, 255]);
        assert_eq!(pixel(&pixels, right - 4., bottom + 4.), [23, 45, 40, 255]);

        select(&mut window, 4);
        let primary = layout_box(&mut window, "split-primary");
        let secondary = layout_box(&mut window, "split-secondary");
        gpu.present(window.scene());
        let pixels = gpu.read_pixels();
        let y = primary.y + 250.;
        assert_eq!(pixel(&pixels, primary.x + 8., y), [183, 220, 155, 255]);
        assert_eq!(pixel(&pixels, secondary.x + 8., y), [169, 202, 217, 255]);
        assert_eq!(
            pixel(&pixels, primary.x + primary.width + 9., y),
            [40, 115, 95, 255]
        );
        assert_eq!(
            pixel(&pixels, primary.x + primary.width + 4., y),
            [23, 45, 40, 255]
        );
        assert_eq!(
            pixel(
                &pixels,
                primary.x + primary.width + 4.,
                primary.y + primary.height / 2.
            ),
            [40, 115, 95, 255]
        );
    }

    #[test]
    fn live_splitter_matches_full_layout_at_both_limits() {
        let mut window = at_desktop_size();
        select(&mut window, 4);
        window.set_viewport(380., HEIGHT as f32);
        window.pump();
        let viewport = window.viewport();
        let mut gpu = WgpuBackend::new_headless(viewport.0 as u32, viewport.1 as u32);
        let doc = window.document();
        let split = doc.by_id("showcase-split").unwrap();
        let root = doc.dom().shadow_root(split).unwrap();
        let row = doc.dom().children(root)[0];
        let divider = doc.dom().children(row)[1];
        let thumb = doc.dom().children(divider)[1];
        let b = find_box(doc.layout_tree(viewport), thumb).unwrap();
        let (x, y) = (b.x + b.width / 2., b.y + b.height / 2.);

        window.dispatch(Event::MouseDown(mouse(Some(thumb), x, y, 1)));
        window.pump();
        window.scene();
        for (position, expected) in [(0., "20"), (viewport.0, "80")] {
            // Warm any solver invalidated by the forced rebuild in the
            // previous iteration before testing the next limit.
            let toward = if position < x { -12. } else { 12. };
            window.dispatch(Event::MouseMove(mouse(Some(split), x + toward, y, 1)));
            window.pump();
            window.scene();
            let reused = window.document().reused_sizing_count();
            window.dispatch(Event::MouseMove(mouse(Some(split), position, y, 1)));
            window.pump();
            gpu.present(window.scene());
            let live = gpu.read_pixels();
            assert_eq!(window.document().reused_sizing_count(), reused + 1);
            assert_eq!(
                window
                    .document()
                    .dom()
                    .element(split)
                    .unwrap()
                    .attr("value"),
                Some(expected)
            );

            let doc = window.document();
            let css = doc.dom().default_style(row).unwrap().to_owned();
            doc.set_default_style(row, &css);
            gpu.present(window.scene());
            let rebuilt = gpu.read_pixels();
            assert!(
                live == rebuilt,
                "live and full-layout pixels differ at {expected}%"
            );
        }
        window.dispatch(Event::MouseUp(mouse(None, viewport.0, y, 0)));
        window.pump();
        assert_eq!(window.mouse_capture_target(), None);
    }

    #[test]
    fn splitter_reflows_during_capture_and_coalesces_layout() {
        let mut window = at_desktop_size();
        select(&mut window, 4);
        let pane = layout_box(&mut window, "split-primary");
        let doc = window.document();
        let split = doc.by_id("showcase-split").unwrap();
        let root = doc.dom().shadow_root(split).unwrap();
        let row = doc.dom().children(root)[0];
        let divider = doc.dom().children(row)[1];
        let thumb = doc.dom().children(divider)[1];
        let viewport = window.viewport();
        let b = find_box(window.document().layout_tree(viewport), thumb).unwrap();
        let (x, y) = (b.x + b.width / 2., b.y + b.height / 2.);
        assert_eq!(window.hit_test((x, y)), Some(thumb));
        window.dispatch(Event::MouseDown(mouse(Some(thumb), x, y, 1)));
        window.pump();
        window.scene();
        assert_eq!(window.mouse_capture_target(), Some(divider));
        let style_passes = window.document().style_pass_count();
        let inputs = std::rc::Rc::new(std::cell::Cell::new(0));
        let input_count = inputs.clone();
        window.add_event_listener(split, move |_, dispatch| {
            if matches!(dispatch.event, Event::Input(_)) {
                input_count.set(input_count.get() + 1);
            }
        });

        window.dispatch(Event::MouseMove(mouse(Some(split), x + 24., y, 1)));
        window.pump();
        window.scene();
        let first = layout_box(&mut window, "split-primary");
        assert!(first.width > pane.width);
        let full_layouts = window.document().relayout_count();
        let incremental = window.document().reused_sizing_count();
        let builds = window.document().scene_build_count();
        for offset in [41., 60., 85.] {
            window.dispatch(Event::MouseMove(mouse(Some(split), x + offset, y, 1)));
        }
        window.pump();
        assert_eq!(inputs.get(), 4);
        assert_eq!(window.document().scene_build_count(), builds);
        window.scene();
        assert_eq!(window.document().scene_build_count(), builds + 1);
        assert_eq!(window.document().style_pass_count(), style_passes);
        assert_eq!(window.document().relayout_count(), full_layouts);
        assert_eq!(window.document().reused_sizing_count(), incremental + 1);
        let live = layout_box(&mut window, "split-primary");
        assert!(live.width > first.width);
        let live_secondary = layout_box(&mut window, "split-secondary");

        // A release at the same coordinate commits the live geometry.
        window.dispatch(Event::MouseUp(mouse(Some(split), x + 85., y, 0)));
        window.pump();
        assert_eq!(window.mouse_capture_target(), None);
        let committed = layout_box(&mut window, "split-primary");
        let committed_secondary = layout_box(&mut window, "split-secondary");
        assert_eq!(live.width, committed.width);
        assert_eq!(
            (live_secondary.x, live_secondary.width),
            (committed_secondary.x, committed_secondary.width)
        );
        assert_eq!(inputs.get(), 4);
    }
}
