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
    let source = input.to_string();
    let get = |key: &str| -> Option<String> {
        // TokenStream string form: `name : my_widget , script : "..." ,`
        let pat = format!("{key} :");
        let start = source.find(&pat)? + pat.len();
        let rest = source[start..].trim_start();
        // Raw string literal r#"..."# or plain "..."
        if let Some(stripped) = rest.strip_prefix("r#\"") {
            let end = stripped.find("\"#")?;
            Some(stripped[..end].to_string())
        } else if let Some(stripped) = rest.strip_prefix('"') {
            let end = stripped.find('"')?;
            Some(stripped[..end].to_string())
        } else {
            // Bare ident (the name).
            let end = rest
                .find(|c: char| c == ',' || c.is_whitespace())
                .unwrap_or(rest.len());
            Some(rest[..end].to_string())
        }
    };

    let Some(name) = get("name") else {
        return quote_err("component_impl! needs `name: ident`");
    };
    // `tag` keeps the original (possibly hyphenated) tag name when it
    // is not a valid Rust ident; `name` is the sanitized identifier.
    let tag = get("tag").unwrap_or_else(|| name.clone());
    let script = get("script").unwrap_or_default();
    let template = get("template").unwrap_or_default();

    // Reassemble a component file and compile with the code backend.
    let file_source = format!("<script>\n{script}\n</script>\n{template}");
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
