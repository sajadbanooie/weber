//! Proc-macro frontend: write components inline in Rust, expanded at
//! compile time — the "macro" compilation backend.
//!
//! ```ignore
//! weber_macros::component_impl! {
//!     name: my_widget,
//!     script: r#"count: u32 = 0;
//!                fn bump(&mut self, window: &mut Window) { self.count += 1; }"#,
//!     template: r#"<button on:click={bump}>{self.count}</button>"#,
//! }
//! // expands to the `code` backend's output: `pub struct my_widget`,
//! // `impl Component`, and `pub fn register(window)`.
//! ```

use proc_macro::TokenStream;

/// Parse `name: ident, script: "...", template: "..."` and expand to
/// the compiled component (same output as `--backend code`).
#[proc_macro]
pub fn component_impl(input: TokenStream) -> TokenStream {
    // Read one token per value. Component source can contain commas,
    // quoted strings and text that looks like another macro argument.
    let mut args = std::collections::HashMap::new();
    let mut tokens = input.into_iter();
    while let Some(key) = tokens.next() {
        if tokens.next().is_none_or(|t| t.to_string() != ":") {
            return quote_err("expected ':' after argument name");
        }
        let Some(value) = tokens.next() else {
            return quote_err("expected argument value");
        };
        let literal = value.to_string();
        let value = match literal.find('"') {
            Some(start) => {
                let Some(end) = literal.rfind('"').filter(|end| *end > start) else {
                    return quote_err("expected string literal");
                };
                literal[start + 1..end].to_owned()
            }
            None => literal,
        };
        args.insert(key.to_string(), value);
        if tokens.next().is_some_and(|t| t.to_string() != ",") {
            return quote_err("expected ',' between arguments");
        }
    }
    let mut get = |key: &str| args.remove(key);
    let Some(name) = get("name") else {
        return quote_err("component_impl! needs `name: ident`");
    };
    // `tag` keeps the original (possibly hyphenated) tag name when it
    // is not a valid Rust ident; `name` is the sanitized identifier.
    let tag = get("tag").unwrap_or_else(|| name.clone());
    let script = get("script").unwrap_or_default();
    let template = get("template").unwrap_or_default();

    // Reassemble a component file and compile with the code backend.
    let file_source =
        get("source").unwrap_or_else(|| format!("<script>\n{script}\n</script>\n{template}"));
    match compiler::compile_component(&tag, &file_source, compiler::Backend::Code) {
        Ok(code) => code
            .parse()
            .unwrap_or_else(|_| quote_err("generated code failed to lex")),
        Err(e) => quote_err(&format!("component {tag}: {e}")),
    }
}

fn quote_err(msg: &str) -> TokenStream {
    format!("compile_error!({msg:?});").parse().unwrap()
}
