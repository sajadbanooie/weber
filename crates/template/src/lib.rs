//! Template IR and the Svelte-subset parser, shared by the compiler
//! (all backends), the proc-macro frontend, and (for the engine
//! backend) the runtime renderer.
//!
//! Supported template syntax:
//! - Elements, static attributes, boolean attributes.
//! - Text interpolation: `{expr}` — a Rust expression over the
//!   component state (`self`), stringified with `ToString`.
//! - Attribute binding: `attr={expr}`.
//! - Class toggles: `class:name={expr}`.
//! - Event handlers: `on:event={handler}` — a method on the
//!   component (`fn handler(&mut self, window: &mut Window)`).
//! - `{#if expr}...{:else}...{/if}`
//! - `{#each expr as item}...{/each}` — items stringified; the item
//!   is in scope as `item` inside the block (as `&str`).
//!
//! Everything else in the HTML is static. Expressions and handlers
//! are stored as source strings; backends inline them as Rust.

/// A parsed component file: template plus the Rust script split into
/// state fields and impl functions.
#[derive(Debug, Default)]
pub struct ComponentFile {
    /// `name: Type = init;` declarations — fields of the generated
    /// struct.
    pub fields: Vec<FieldDecl>,
    /// Free functions/methods from the `<script>` block, kept as
    /// source (injected into the generated impl).
    pub impl_src: String,
    /// Component stylesheet: `<style>` blocks, scoped to this
    /// component's shadow trees (like shadow-DOM `<style>`).
    pub styles: String,
    /// The parsed template.
    pub template: Vec<TNode>,
}

#[derive(Debug)]
pub struct FieldDecl {
    /// Observed host attribute for a prop, absent for ordinary state.
    pub attribute: Option<String>,
    pub name: String,
    pub ty: String,
    pub init: String,
}

/// One node in the template IR.
#[derive(Debug, Clone)]
pub enum TNode {
    /// Legacy Rust shorthand. Parsed slots are ordinary elements.
    Slot { name: Option<String>, id: usize },
    /// `{#await expr}pending{:then value}...{:catch error}...{/await}`.
    Await {
        expr: String,
        /// `{:then value}` binding name (default `value`).
        then_var: String,
        /// `{:catch error}` binding name (default `error`).
        catch_var: String,
        pending: Vec<TNode>,
        then: Vec<TNode>,
        catch: Vec<TNode>,
        id: usize,
    },
    /// `{#if cond}...{:else}...{/if}`.
    If {
        cond: String,
        then: Vec<TNode>,
        els: Vec<TNode>,
        id: usize,
    },
    /// `{#each expr as item}...{/each}`. Items are stringified; the
    /// item variable (a `&str`) is in scope for inner expressions.
    /// `{#each expr as item (key)}` keys the block for diffed reordering.
    Each {
        expr: String,
        item: String,
        body: Vec<TNode>,
        id: usize,
        /// Optional `(key)` keyed-each expression (`{#each xs as x (key)}`).
        key: Option<String>,
    },
    Element {
        tag: String,
        attrs: Vec<TAttr>,
        /// children
        children: Vec<TNode>,
        /// Stable index used by backends to cache this node's DOM id.
        id: usize,
    },
    Text {
        /// Static text, possibly containing `{expr}` interpolations.
        segments: Vec<TSegment>,
        id: usize,
    },
}

#[derive(Debug, Clone)]
pub enum TSegment {
    Static(String),
    /// Rust expression over state, evaluated ONCE at build.
    Dynamic(String),
    /// `{=expr}` — reactive: re-evaluated on every render.
    Reactive(String),
}

#[derive(Debug, Clone)]
pub enum TAttr {
    Static {
        name: String,
        value: String,
    },
    /// `attr={expr}` — evaluated ONCE at build.
    Bound {
        name: String,
        expr: String,
    },
    /// `bind:attr={expr}` — reactive: re-applied every render.
    Reactive {
        name: String,
        expr: String,
    },
    /// `bind:attr={expr}` — two-way: reactive + write-back.
    Bind {
        name: String,
        expr: String,
    },
    /// `class:name={expr}` — toggle per render.
    ClassToggle {
        name: String,
        expr: String,
    },
    /// `on:event={handler}` — handler method name.
    Event {
        event: String,
        handler: String,
    },
}

// ---- parser ----------------------------------------------------------------

/// Parse a component file: `<script>...</script>` plus template.
pub fn parse_component(source: &str) -> Result<ComponentFile, String> {
    let mut file = ComponentFile::default();

    // Extract <style> blocks from the whole source: they become the
    // component's scoped stylesheet, not template content. Do this
    // before pulling out <script> so a style block placed above the
    // script is not discarded.
    let mut without_styles = String::new();
    let mut scan = source;
    while let Some(start) = scan.find("<style>") {
        without_styles.push_str(&scan[..start]);
        let after = &scan[start + "<style>".len()..];
        let end = after.find("</style>").ok_or("unclosed <style>")?;
        file.styles.push_str(&after[..end]);
        file.styles.push('\n');
        scan = &after[end + "</style>".len()..];
    }
    without_styles.push_str(scan);

    // Extract <script> blocks in place, keeping any template content
    // before or between them.
    let mut template_src = String::new();
    let mut scan = without_styles.as_str();
    while let Some(script_start) = scan.find("<script>") {
        template_src.push_str(&scan[..script_start]);
        let after = &scan[script_start + "<script>".len()..];
        let script_end = after.find("</script>").ok_or("unclosed <script>")?;
        parse_script(&after[..script_end], &mut file)?;
        scan = &after[script_end + "</script>".len()..];
    }
    template_src.push_str(scan);
    let rest = template_src.as_str();

    let mut parser = TemplateParser {
        src: rest,
        pos: 0,
        next_id: 0,
    };
    file.template = parser.parse_nodes(&["/each", "/if", "{:else}"])?;
    parser.skip_ws();
    if parser.pos < parser.src.len() {
        return Err(format!("unexpected trailing input at byte {}", parser.pos));
    }
    Ok(file)
}

/// Split the script into `name: Type = init;` field declarations
/// (top-level) and everything else (impl methods, kept verbatim).
fn parse_script(script: &str, file: &mut ComponentFile) -> Result<(), String> {
    // Field declarations: `ident: Type = expr;` at line start. The
    // initializer may span lines (a `vec![...]` over several rows, a
    // struct literal): accumulate until the brackets balance and the
    // declaration terminates with `;`.
    let mut impl_lines = Vec::new();
    let mut lines = script.lines();
    while let Some(line) = lines.next() {
        let trimmed = line.trim();
        let prop = trimmed
            .strip_prefix("prop")
            .and_then(|rest| rest.strip_prefix(char::is_whitespace))
            .map(str::trim_start);
        let trimmed = prop.unwrap_or(trimmed);
        if prop.is_some() && !is_field_decl_start(trimmed) {
            return Err(format!("malformed prop declaration: {line}"));
        }
        if is_field_decl_start(trimmed) {
            let mut decl = trimmed.to_string();
            while !field_decl_complete(&decl) {
                let Some(next) = lines.next() else {
                    return Err(format!("unterminated field declaration: {decl}"));
                };
                decl.push('\n');
                decl.push_str(next.trim());
            }
            let (name, ty, init) = split_field_decl(&decl)
                .ok_or_else(|| format!("malformed field declaration: {decl}"))?;
            let attribute = if prop.is_some() {
                if init.is_empty() {
                    return Err(format!("missing default for prop {name}"));
                }
                match ty.as_str() {
                    "bool" if init != "false" => {
                        return Err(format!("bool prop {name} must default to false"));
                    }
                    "bool" | "String" | "u8" | "u16" | "u32" | "u64" | "u128" | "usize" | "i8"
                    | "i16" | "i32" | "i64" | "i128" | "isize" => {}
                    _ => return Err(format!("unsupported prop type {ty} for {name}")),
                }
                let attr = name.replace('_', "-").to_ascii_lowercase();
                if file
                    .fields
                    .iter()
                    .any(|f| f.attribute.as_ref() == Some(&attr))
                {
                    return Err(format!("duplicate prop attribute {attr}"));
                }
                Some(attr)
            } else {
                None
            };
            file.fields.push(FieldDecl {
                name,
                ty,
                init,
                attribute,
            });
        } else {
            impl_lines.push(line);
        }
    }
    file.impl_src.push_str(&impl_lines.join("\n"));
    file.impl_src.push('\n');
    Ok(())
}

/// The start of a field declaration: `ident: Type = …` (possibly
/// continued on the next lines).
fn is_field_decl_start(line: &str) -> bool {
    let Some(colon) = line.find(':') else {
        return false;
    };
    let head = &line[..colon];
    if head.is_empty()
        || !head.chars().all(|c| c.is_alphanumeric() || c == '_')
        || head.starts_with(|c: char| c.is_numeric())
    {
        return false;
    }
    !line.starts_with("fn ") && line.contains('=')
}

/// A declaration is complete once every bracket opened in it is
/// closed again and it ends with `;`. (Brackets inside string
/// literals are counted too — keep them balanced in initializers.)
fn field_decl_complete(decl: &str) -> bool {
    let depth: i64 = decl
        .chars()
        .map(|c| match c {
            '(' | '[' | '{' => 1,
            ')' | ']' | '}' => -1,
            _ => 0,
        })
        .sum();
    depth <= 0 && decl.trim_end().ends_with(';')
}

fn split_field_decl(line: &str) -> Option<(String, String, String)> {
    let line = line.trim_end_matches(';').trim();
    let colon = line.find(':')?;
    let name = line[..colon].trim().to_string();
    let rest = &line[colon + 1..];
    let eq = rest.find('=')?;
    let ty = rest[..eq].trim().to_string();
    let init = rest[eq + 1..].trim().to_string();
    Some((name, ty, init))
}

struct TemplateParser<'a> {
    src: &'a str,
    pos: usize,
    next_id: usize,
}

impl<'a> TemplateParser<'a> {
    fn id(&mut self) -> usize {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    fn skip_ws(&mut self) {
        while self.pos < self.src.len() && self.src[self.pos..].starts_with(char::is_whitespace) {
            self.pos += 1;
        }
    }

    fn starts(&self, s: &str) -> bool {
        self.src[self.pos..].starts_with(s)
    }

    fn parse_nodes(&mut self, stop: &[&str]) -> Result<Vec<TNode>, String> {
        let mut nodes = Vec::new();
        loop {
            self.skip_ws();
            if self.pos >= self.src.len()
                || stop.iter().any(|s| self.starts(s))
                || self.starts("</")
            {
                return Ok(nodes);
            }
            if self.starts("{#") {
                nodes.push(self.parse_block()?);
            } else if self.starts("<!--") {
                let end = self.src[self.pos..].find("-->").ok_or("unclosed comment")?;
                self.pos += end + 3;
            } else if self.starts("<") {
                nodes.push(self.parse_element()?);
            } else {
                nodes.push(self.parse_text()?);
            }
        }
    }

    fn parse_block(&mut self) -> Result<TNode, String> {
        // {#each expr as item} ... {/each}
        // {#if expr} ... {:else} ... {/if}
        if self.starts("{#each") {
            self.pos += "{#each".len();
            let header = self.take_until('}')?;
            self.pos += 1;
            let (expr, item_rest) = header
                .split_once(" as ")
                .ok_or("each block needs `as`: {#each expr as item}")?;
            let expr = expr.trim().to_string();
            let item_rest = item_rest.trim();
            let (item, key) = if let Some(open) = item_rest.find('(') {
                let it = item_rest[..open].trim().to_string();
                let close = item_rest[open + 1..]
                    .rfind(')')
                    .ok_or("unclosed keyed-each `(key)`")?;
                let k = item_rest[open + 1..open + 1 + close].trim().to_string();
                (it, Some(k))
            } else {
                (item_rest.to_string(), None)
            };
            if !is_ident(&item) {
                return Err(format!("bad each item name: {item}"));
            }
            let mut body = self.parse_nodes(&["{/each}"])?;
            if !self.starts("{/each}") {
                return Err("unclosed each block".into());
            }
            self.pos += "{/each}".len();
            let id = self.id();
            Ok(TNode::Each {
                expr,
                item,
                body: std::mem::take(&mut body),
                id,
                key,
            })
        } else if self.starts("{#await") {
            self.pos += "{#await".len();
            let header = self.take_until('}')?.trim().to_string();
            self.pos += 1;
            // `{#await expr}` / `{#await expr then value}` / `{#await expr catch error}`
            let (expr, then_var, catch_var) = if let Some((e, rest)) = header.split_once(" then ") {
                let rest = rest.trim();
                let (then_var, _catch) = rest.split_once(" catch ").unwrap_or((rest, ""));
                (
                    e.trim().to_string(),
                    then_var.trim().to_string(),
                    "error".to_string(),
                )
            } else if let Some((e, rest)) = header.split_once(" catch ") {
                (
                    e.trim().to_string(),
                    "value".to_string(),
                    rest.trim().to_string(),
                )
            } else {
                (header.clone(), "value".to_string(), "error".to_string())
            };
            let pending = self.parse_nodes(&["{:then", "{:catch", "{/await}"])?;
            let mut then_var = then_var;
            let mut catch_var = catch_var;
            let then = if self.starts("{:then") {
                self.pos += "{:then".len();
                let tv = self.take_until('}')?.trim().to_string();
                self.pos += 1;
                if !tv.is_empty() {
                    then_var = tv;
                }
                self.parse_nodes(&["{:catch", "{/await}"])?
            } else {
                Vec::new()
            };
            let catch = if self.starts("{:catch") {
                self.pos += "{:catch".len();
                let cv = self.take_until('}')?.trim().to_string();
                self.pos += 1;
                if !cv.is_empty() {
                    catch_var = cv;
                }
                self.parse_nodes(&["{/await}"])?
            } else {
                Vec::new()
            };
            // `catch`'s parse_nodes stops at `{/await}`; consume it.
            self.pos += "{/await}".len();
            let id = self.id();
            Ok(TNode::Await {
                expr,
                then_var,
                catch_var,
                pending,
                then,
                catch,
                id,
            })
        } else if self.starts("{#if") {
            self.pos += "{#if".len();
            let cond = self.take_until('}')?.trim().to_string();
            self.pos += 1;
            let then = self.parse_nodes(&["{:else}", "{/if}"])?;
            let els = if self.starts("{:else}") {
                self.pos += "{:else}".len();
                self.parse_nodes(&["{/if}"])?
            } else {
                Vec::new()
            };
            if !self.starts("{/if}") {
                return Err("unclosed if block".into());
            }
            self.pos += "{/if}".len();
            let id = self.id();
            Ok(TNode::If {
                cond,
                then,
                els,
                id,
            })
        } else {
            Err(format!("unknown block at byte {}", self.pos))
        }
    }

    fn parse_element(&mut self) -> Result<TNode, String> {
        self.pos += 1; // '<'
        let tag = self.take_while(|c| c.is_alphanumeric() || c == '-' || c == '_')?;
        if tag.is_empty() {
            return Err(format!("bad tag at byte {}", self.pos));
        }
        let mut attrs = Vec::new();
        let self_closing;
        loop {
            self.skip_ws();
            if self.starts("/>") {
                self.pos += 2;
                self_closing = true;
                break;
            }
            if self.starts(">") {
                self.pos += 1;
                self_closing = false;
                break;
            }
            attrs.push(self.parse_attr()?);
        }
        let close = format!("</{tag}>");
        let children = if self_closing {
            Vec::new()
        } else {
            let kids = self.parse_nodes(&[&close])?;
            if !self.starts(&close) {
                return Err(format!("unclosed <{tag}>"));
            }
            self.pos += close.len();
            kids
        };
        let id = self.id();
        Ok(TNode::Element {
            tag,
            attrs,
            children,
            id,
        })
    }

    fn parse_attr(&mut self) -> Result<TAttr, String> {
        let name =
            self.take_while(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | ':' | '.'))?;
        if name.is_empty() {
            return Err(format!("bad attribute at byte {}", self.pos));
        }
        self.skip_ws();
        if self.starts("={") {
            self.pos += "={".len();
            let expr = self.take_until_brace()?;
            self.pos += 1;
            if let Some(class_name) = name.strip_prefix("class:") {
                Ok(TAttr::ClassToggle {
                    name: class_name.to_string(),
                    expr,
                })
            } else if let Some(bind) = name.strip_prefix("bind:") {
                Ok(TAttr::Bind {
                    name: bind.to_string(),
                    expr,
                })
            } else if let Some(ev) = name.strip_prefix("on:") {
                Ok(TAttr::Event {
                    event: ev.to_string(),
                    handler: expr,
                })
            } else {
                Ok(TAttr::Bound { name, expr })
            }
        } else if self.starts("=") {
            self.pos += 1;
            let quote = self.src[self.pos..]
                .chars()
                .next()
                .ok_or("unterminated attribute value")?;
            if quote != '"' && quote != '\'' {
                return Err("attribute values must be quoted".into());
            }
            self.pos += 1;
            let value = self.take_until(quote)?;
            self.pos += 1;
            Ok(TAttr::Static { name, value })
        } else if let Some(ev) = name.strip_prefix("on:") {
            // Bare on:event is invalid; require ={handler}.
            Err(format!("on:{ev} needs a handler: on:{ev}={{method}}"))
        } else {
            Ok(TAttr::Static {
                name,
                value: String::new(),
            })
        }
    }

    fn parse_text(&mut self) -> Result<TNode, String> {
        let mut segments = Vec::new();
        let mut buf = String::new();
        while self.pos < self.src.len()
            && !self.starts("<")
            && !self.starts("{#")
            && !self.starts("{:")
        {
            if self.starts("{=") {
                if !buf.is_empty() {
                    segments.push(TSegment::Static(std::mem::take(&mut buf)));
                }
                self.pos += "{=".len();
                let expr = self.take_until_brace()?;
                self.pos += 1;
                segments.push(TSegment::Reactive(expr));
            } else if self.starts("{") {
                if !buf.is_empty() {
                    segments.push(TSegment::Static(std::mem::take(&mut buf)));
                }
                self.pos += 1;
                let expr = self.take_until_brace()?;
                self.pos += 1;
                segments.push(TSegment::Dynamic(expr));
            } else {
                let c = self.src[self.pos..].chars().next().unwrap();
                buf.push(c);
                self.pos += c.len_utf8();
            }
        }
        if !buf.is_empty() {
            segments.push(TSegment::Static(buf));
        }
        if segments.is_empty() {
            return Err(format!("empty text node at byte {}", self.pos));
        }
        let id = self.id();
        Ok(TNode::Text { segments, id })
    }

    /// Take until (not including) the next unquoted `}`.
    fn take_until_brace(&mut self) -> Result<String, String> {
        let mut depth = 1usize;
        let mut out = String::new();
        while self.pos < self.src.len() {
            let c = self.src[self.pos..].chars().next().unwrap();
            match c {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        return Ok(out);
                    }
                }
                _ => {}
            }
            out.push(c);
            self.pos += c.len_utf8();
        }
        Err("unclosed `{`".into())
    }

    fn take_until(&mut self, end: char) -> Result<String, String> {
        let start = self.pos;
        while self.pos < self.src.len() {
            let c = self.src[self.pos..].chars().next().unwrap();
            if c == end {
                return Ok(self.src[start..self.pos].to_string());
            }
            self.pos += c.len_utf8();
        }
        Err(format!("unclosed, expected `{end}`"))
    }

    fn take_while(&mut self, f: impl Fn(char) -> bool) -> Result<String, String> {
        let start = self.pos;
        while self.pos < self.src.len() {
            let c = self.src[self.pos..].chars().next().unwrap();
            if !f(c) {
                break;
            }
            self.pos += c.len_utf8();
        }
        Ok(self.src[start..self.pos].to_string())
    }
}

fn is_ident(s: &str) -> bool {
    !s.is_empty()
        && s.chars().all(|c| c.is_alphanumeric() || c == '_')
        && !s.starts_with(|c: char| c.is_numeric())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyed_each_parses_key_expression() {
        let c = parse_component("{#each xs as x (x.id)}<li>{x.name}</li>{/each}").unwrap();
        match &c.template[0] {
            TNode::Each { key, item, .. } => {
                assert_eq!(item, "x");
                assert_eq!(key.as_deref(), Some("x.id"));
            }
            _ => panic!("expected keyed each"),
        }
    }

    #[test]
    fn parses_component_with_bindings_blocks_and_handlers() {
        let src = r#"
<script>
count: u32 = 0;
items: Vec<String> = vec!["a".into()];
fn increment(&mut self) { self.count += 1; }
</script>
<div class="box" class:hot={count > 2} bind:title={count.to_string()}>
  clicked {=count} times
  <button on:click={increment}>+</button>
  {#if count > 0}<p>positive</p>{/if}
  <ul>{#each items as item}<li>{item}</li>{/each}</ul>
</div>"#;
        let file = parse_component(src).unwrap();
        assert_eq!(file.fields.len(), 2);
        assert_eq!(file.fields[0].name, "count");
        assert!(file.impl_src.contains("fn increment"));

        #[test]
        fn multi_line_field_initializers_parse_as_one_field() {
            let src = r#"
<script>
shortcuts: Vec<String> = vec![
    "a (paren) one".to_string(),
    "two".to_string(),
];
count: u32 = 0;
fn noop(&mut self) {}
</script>
<p>hi</p>"#;
            let file = parse_component(src).unwrap();
            assert_eq!(file.fields.len(), 2, "fields: {:?}", file.fields);
            assert_eq!(file.fields[0].name, "shortcuts");
            assert!(file.fields[0].init.contains("\"two\".to_string()"));
            assert_eq!(file.fields[1].name, "count");
            assert!(file.impl_src.contains("fn noop"));
        }
        // Find the div, its attrs, and the blocks.
        let TNode::Element {
            tag,
            attrs,
            children,
            ..
        } = &file.template[0]
        else {
            panic!("root element")
        };
        assert_eq!(tag, "div");
        assert!(
            attrs
                .iter()
                .any(|a| matches!(a, TAttr::ClassToggle { name, .. } if name == "hot"))
        );
        assert!(
            attrs
                .iter()
                .any(|a| matches!(a, TAttr::Bind { name, .. } if name == "title"))
        );
        let find = |pred: &dyn Fn(&TNode) -> bool| children.iter().find(|c| pred(c));
        let btn = find(&|c| matches!(c, TNode::Element { tag, .. } if tag == "button")).unwrap();
        let TNode::Element { attrs, .. } = btn else {
            unreachable!()
        };
        assert!(attrs.iter().any(
            |a| matches!(a, TAttr::Event { event, handler } if event == "click" && handler == "increment")));
        assert!(children.iter().any(|c| matches!(c, TNode::If { .. })));
        let ul = find(&|c| matches!(c, TNode::Element { tag, .. } if tag == "ul")).unwrap();
        let TNode::Element {
            children: li_children,
            ..
        } = ul
        else {
            unreachable!()
        };
        assert!(matches!(&li_children[0], TNode::Each { item, .. } if item == "item"));
    }

    #[test]
    fn interpolation_and_static_text_mix() {
        let file = parse_component("<p>hello {name} and {=name}!</p>").unwrap();
        let TNode::Element { children, .. } = &file.template[0] else {
            panic!("element")
        };
        let TNode::Text { segments, .. } = &children[0] else {
            panic!("text")
        };
        assert!(matches!(&segments[0], TSegment::Static(s) if s == "hello "));
        assert!(matches!(&segments[1], TSegment::Dynamic(e) if e == "name"));
        assert!(matches!(&segments[2], TSegment::Static(s) if s == " and "));
        assert!(matches!(&segments[3], TSegment::Reactive(e) if e == "name"));
        assert!(matches!(&segments[4], TSegment::Static(s) if s == "!"));
    }

    #[test]
    fn await_block_parses_branches() {
        let c = parse_component("{#await x}p{:then v}ok{:catch e}err{/await}").unwrap();
        match &c.template[0] {
            TNode::Await {
                then_var,
                catch_var,
                ..
            } => {
                assert_eq!(then_var, "v");
                assert_eq!(catch_var, "e");
            }
            _ => panic!("await"),
        }
    }

    #[test]
    fn props_and_slots_keep_their_public_names() {
        let file = parse_component(
            r#"<script>
prop max_items: u8 = 3;
prop compact: bool = false;
count: usize = 0;
</script><slot name="header" class="heading"></slot><slot>fallback</slot>"#,
        )
        .unwrap();
        assert_eq!(file.fields[0].attribute.as_deref(), Some("max-items"));
        assert_eq!(file.fields[1].attribute.as_deref(), Some("compact"));
        assert_eq!(file.fields[2].attribute, None);
        assert!(
            matches!(&file.template[0], TNode::Element { tag, attrs, .. } if tag == "slot" && attrs.len() == 2)
        );
        assert!(
            matches!(&file.template[1], TNode::Element { tag, children, .. } if tag == "slot" && !children.is_empty())
        );
    }

    #[test]
    fn rejects_invalid_prop_contracts() {
        for script in [
            "prop compact: bool = true;",
            "prop data: Vec<u8> = vec![];",
            "prop max_items: u8 = 1;\nprop MAX_ITEMS: i32 = 2;",
        ] {
            assert!(parse_component(&format!("<script>{script}</script>")).is_err());
        }
    }

    #[test]
    fn style_block_before_script_is_scoped_and_not_template() {
        let src = r#"<style>
::slotted(.highlight) { background: #fef9c3; }
:host { display: block; }
</style>
<script>
count: u32 = 0;
</script>
<div>{=count}</div>"#;
        let file = parse_component(src).unwrap();
        assert!(file.styles.contains("::slotted(.highlight)"));
        assert!(file.styles.contains(":host"));
        assert_eq!(file.fields.len(), 1);
        assert!(file.template.iter().all(
            |n| !matches!(n, TNode::Element { tag, .. } if tag == "style" || tag == "script")
        ));
    }

    #[test]
    fn errors_on_bad_syntax() {
        assert!(parse_component("<div>").is_err());
        assert!(parse_component("{#each xs}<li>{x}</li>{/each}").is_err());
        assert!(parse_component("<button on:click>+</button>").is_err());
    }
}
