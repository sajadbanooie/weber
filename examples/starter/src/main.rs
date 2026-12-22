include!(concat!(env!("OUT_DIR"), "/app.rs"));

fn main() {
    run();
}

#[cfg(test)]
mod tests {
    #[test]
    fn greeting_button_updates_the_page() {
        let mut window = super::window();
        let button = window.document().by_id("greet").unwrap();
        let message = window.document().by_id("message").unwrap();
        assert!(window.document().text_content(message).is_empty());

        window.dispatch(ui::Event::Click(ui::MouseData {
            target: Some(button),
            x: 0.0,
            y: 0.0,
            button: ui::MouseButton::Left,
            buttons: 0,
            modifiers: ui::Modifiers::NONE,
            detail: 1,
            related_target: None,
        }));
        window.pump();

        assert_eq!(window.document().text_content(message), "Hello from Weber!");
    }
}
