pub fn main(window: &mut ui::Window) {
    let button = window.document().by_id("save").expect("save button");
    let message = window.document().by_id("message").expect("message");

    window.add_event_listener(button, move |window, event| {
        if matches!(&event.event, ui::Event::Click(_)) {
            window.document().set_text(message, "Changes saved.");
        }
    });
}
