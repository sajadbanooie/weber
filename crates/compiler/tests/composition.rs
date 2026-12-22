//! `<OtherComponent/>` composition + two-way `bind:`.
use compiler::{Backend, compile_component};

#[test]
fn other_component_tag_is_emitted() {
    let out = compile_component(
        "wrapper",
        r#"<script></script><OtherComponent prop="x" />"#,
        Backend::Engine,
    )
    .unwrap();
    assert!(out.contains("TNode::Element"), "element emitted");
    assert!(
        out.contains("\"OtherComponent\""),
        "OtherComponent tag preserved: {out}"
    );
    assert!(out.contains("TAttr::Static"), "props preserved");
}

#[test]
fn bind_is_two_way() {
    let src = r#"<script>
name: String = String::new();
</script>
<input bind:value={self.name} />"#;
    let out = compile_component("form", src, Backend::Engine).unwrap();
    assert!(out.contains("Slot::Attr"), "reactive attr slot: {out}");
    assert!(out.contains("\"value\""), "binds value attribute");
    assert!(
        out.contains("if let Event::Input(_) = event"),
        "two-way write-back: {out}"
    );
    assert!(out.contains("self.name ="), "sets state field: {out}");
    assert!(
        out.contains("attr(\"value\")"),
        "reads value attribute: {out}"
    );
}

#[test]
fn await_emits_branch_slots() {
    let src = r#"<script>
r: Result<u32, String> = Ok(1);
</script>
{#await self.r}loading{:then value}ok {value}{:catch error}err {error}{/await}"#;
    let out = compile_component("a", src, Backend::Engine).unwrap();
    assert!(out.contains("TNode::Await"), "await node: {out}");
    eprintln!("OUT={out}");
    assert!(out.contains("Slot::Await"), "await slot: {out}");
    assert!(out.contains("AwaitState::Ready"), "then ready: {out}");
    assert!(out.contains("AwaitState::Failed"), "catch failed: {out}");
}
