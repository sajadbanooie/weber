//! A [`StyleEngine`] backed by Stylo — Servo's CSS engine.
//!
//! Full selector grammar (combinators, attribute selectors,
//! pseudo-classes, specificity), shorthand expansion, `!important`,
//! and real error recovery. Matched declarations are serialized to
//! `name: value` pairs and applied through the shared value layer in
//! `style-core::decls`, so the property vocabulary is defined there;
//! anything the value layer can't parse is ignored exactly like
//! unknown properties.
//!
//! Scoped sheets share the same parser and matcher. Shadow boundaries
//! affect selector visibility, inheritance and cascade precedence.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt::{self, Debug};
use style_core::ElementStyle;

use dom::{Document, NodeId};
use selectors::Element;
use selectors::attr::{
    AttrSelectorOperation, CaseSensitivity, NamespaceConstraint, ParsedAttrSelectorOperation,
};
use selectors::context::{
    MatchingContext, MatchingForInvalidation, MatchingMode, NeedsSelectorFlags, QuirksMode,
};
use selectors::matching::{SelectorCaches, matches_selector};
use selectors::parser::{Component, RelativeSelector};
use selectors::visitor::SelectorVisitor;
use selectors::{OpaqueElement, SelectorList};
use style::properties::{
    Importance, PropertyDeclaration, PropertyDeclarationId, declaration_block::AppendableValue,
};
use style::selector_parser::{SelectorImpl, SelectorParser};
use style::servo_arc::Arc;
use style::stylesheets::{AllowImportRules, CssRule, Origin, Stylesheet, UrlExtraData};
use style_core::{
    ComputedStyle, Length, StyleEngine, StyleMap, StyleState, apply_declarations,
    parse_declarations,
};
use style_traits::{CssWriter, ToCss};

/// One declaration from a stylesheet rule, serialized.
#[derive(Clone, Debug)]
struct Decl {
    name: String,
    value: String,
    important: bool,
    /// The typed declaration; consumed directly for length-valued
    /// properties, with `name`/`value` as the fallback layer.
    typed: Option<PropertyDeclaration>,
}

/// A stylesheet selector paired with its cascade identity.
struct Rule {
    /// Stylo-parsed selector (with full specificity support).
    selector: selectors::parser::Selector<SelectorImpl>,
    specificity: u32,
    /// Source order across the whole stylesheet.
    order: usize,
    decls: Vec<Decl>,
    /// `@media` condition, if the rule came from a conditional block.
    media: Option<style_core::MediaQueryList>,
    /// `@supports` condition, if the rule came from a supports block.
    supports: Option<style_core::SupportsCondition>,
}

/// `@keyframes` with the `@media`/`@supports` conditions of their
/// block, if any.
struct KeyframesEntry {
    media: Option<style_core::MediaQueryList>,
    supports: Option<style_core::SupportsCondition>,
    frames: Vec<(f32, Vec<(String, String)>)>,
}

/// Parse one stylesheet's rules (shared by the document and scoped
/// styles).
fn parse_rules(
    css: &str,
    order_start: usize,
) -> (
    Vec<Rule>,
    std::collections::HashMap<String, KeyframesEntry>,
    Vec<style_core::FontFaceDecl>,
) {
    // `@media`/`@supports` blocks are extracted and their rules
    // tagged with the conditions (both can nest either way).
    let (cleaned, media_blocks) = style_core::split_media_blocks(css);
    let mut keyframes = std::collections::HashMap::new();
    let mut rules = Vec::new();
    let mut order = order_start;
    let mut font_faces = Vec::new();
    let mut ingest =
        |block: &str,
         media: Option<style_core::MediaQueryList>,
         rules: &mut Vec<Rule>,
         order: &mut usize,
         keyframes: &mut std::collections::HashMap<String, KeyframesEntry>| {
            let (block_clean, supports_blocks) = style_core::split_supports_blocks(block);
            let (mut inner, next, kf) = parse_rules_inner(&block_clean, *order, &mut font_faces);
            *order = next;
            for rule in &mut inner {
                rule.media = media.clone();
            }
            rules.extend(inner);
            for (name, frames) in kf {
                keyframes.insert(
                    name,
                    KeyframesEntry {
                        media: media.clone(),
                        supports: None,
                        frames,
                    },
                );
            }
            for (cond, sblock) in supports_blocks {
                let (mut inner, next, kf) = parse_rules_inner(&sblock, *order, &mut font_faces);
                *order = next;
                for rule in &mut inner {
                    rule.media = media.clone();
                    rule.supports = Some(cond.clone());
                }
                rules.extend(inner);
                for (name, frames) in kf {
                    keyframes.insert(
                        name,
                        KeyframesEntry {
                            media: media.clone(),
                            supports: Some(cond.clone()),
                            frames,
                        },
                    );
                }
            }
        };
    ingest(&cleaned, None, &mut rules, &mut order, &mut keyframes);
    for (query, block) in media_blocks {
        ingest(&block, Some(query), &mut rules, &mut order, &mut keyframes);
    }
    (rules, keyframes, font_faces)
}

fn parse_rules_inner(
    css: &str,
    order_start: usize,
    font_faces: &mut Vec<style_core::FontFaceDecl>,
) -> (Vec<Rule>, usize, style_core::KeyframesMap) {
    let mut keyframes = style_core::KeyframesMap::new();
    let lock = style::shared_lock::SharedRwLock::new();
    let url_data: UrlExtraData = url::Url::parse("about:blank").unwrap().into();
    let media = Arc::new(lock.wrap(style::media_queries::MediaList::empty()));
    let sheet = Stylesheet::from_str(
        css,
        url_data,
        Origin::Author,
        media,
        lock.clone(),
        None,
        None,
        QuirksMode::NoQuirks,
        AllowImportRules::No,
    );
    let guard = lock.read();
    let contents = sheet.contents.read_with(&guard);
    let mut rules = Vec::new();
    let mut order = order_start;
    for rule in contents.rules(&guard) {
        if let CssRule::FontFace(ff) = rule {
            let ff = ff.read_with(&guard);
            let d = &ff.descriptors;
            let family = d.font_family.as_ref().map(|f| {
                let mut s = String::new();
                let _ = ToCss::to_css(f, &mut CssWriter::new(&mut s));
                s.trim_matches(|c| c == '"' || c == '\'').to_string()
            });
            if let Some(family) = family {
                let (mut urls, mut local) = (Vec::new(), Vec::new());
                if let Some(src) = &d.src {
                    for source in &src.0 {
                        match source {
                            style::font_face::Source::Url(u) => {
                                // The original (unresolved) string —
                                // it keys embedder-provided bytes.
                                let mut s = String::new();
                                let _ = ToCss::to_css(u, &mut CssWriter::new(&mut s));
                                let key = s
                                    .trim_start_matches("url(")
                                    .trim_end_matches(')')
                                    .trim_matches(|c| c == '"' || c == '\'')
                                    .to_string();
                                urls.push(key);
                            }
                            style::font_face::Source::Local(name) => {
                                let mut s = String::new();
                                let _ = ToCss::to_css(name, &mut CssWriter::new(&mut s));
                                local.push(s.trim_matches(|c| c == '"' || c == '\'').to_string());
                            }
                        }
                    }
                }
                font_faces.push(style_core::FontFaceDecl {
                    family,
                    urls,
                    local,
                    weight: d.font_weight.as_ref().and_then(|w| {
                        w.compute()
                            .map(|r| (r.0.value() as u16, r.1.value() as u16))
                    }),
                    italic: d.font_style.as_ref().map(|_| true),
                });
            }
            continue;
        }
        if let CssRule::Keyframes(kf) = rule {
            let kf = kf.read_with(&guard);
            let name = kf.name.as_atom().to_string();
            let mut stops = Vec::new();
            for keyframe in kf.keyframes.iter() {
                let keyframe = keyframe.read_with(&guard);
                let block = keyframe.block.read_with(&guard);
                let decls: Vec<(String, String)> = block
                    .declaration_importance_iter()
                    .map(|(decl, _)| {
                        let mut v = String::new();
                        let _ = decl.to_css(&mut v);
                        (serialize_id(decl.id()), v)
                    })
                    .collect();
                // Selectors have no public iteration; serialize ("0%",
                // "50%") — from/to convert to percentages at parse.
                for sel in keyframe.selector.to_css_string().split(',') {
                    let offset: f32 = sel
                        .trim()
                        .strip_suffix('%')
                        .and_then(|p| p.trim().parse().ok())
                        .map(|p: f32| p / 100.0)
                        .unwrap_or(0.0);
                    stops.push((offset, decls.clone()));
                }
            }
            stops.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
            keyframes.insert(name, stops);
            continue;
        }
        let CssRule::Style(style_rule) = rule else {
            continue;
        };
        let style_rule = style_rule.read_with(&guard);
        let block = style_rule.block.read_with(&guard);
        // A var() shorthand serializes to empty strings on its pending
        // longhands. Recover the original CSS once, at its cascade position,
        // so the value layer can expand it after variable substitution.
        let mut pending = HashSet::new();
        let decls: Vec<Decl> = block
            .declaration_importance_iter()
            .filter_map(|(decl, importance)| {
                let important = importance == Importance::Important;
                if let PropertyDeclaration::WithVariables(_) = decl
                    && let PropertyDeclarationId::Longhand(id) = decl.id()
                {
                    for shorthand in id.shorthands() {
                        if let Some(AppendableValue::Css(css)) =
                            shorthand.get_shorthand_appendable_value(&[decl])
                        {
                            return pending.insert(shorthand.name()).then(|| Decl {
                                name: shorthand.name().to_owned(),
                                value: css.to_owned(),
                                important,
                                typed: None,
                            });
                        }
                    }
                }
                let mut value = String::new();
                let _ = decl.to_css(&mut value);
                Some(Decl {
                    name: serialize_id(decl.id()),
                    value,
                    important,
                    // Weber currently lays out horizontal LTR text only.
                    typed: Some(decl.to_physical(style::logical_geometry::WritingMode::empty())),
                })
            })
            .collect();
        for selector in style_rule.selectors.slice() {
            rules.push(Rule {
                specificity: selector.specificity(),
                order,
                decls: decls.clone(),
                selector: selector.clone(),
                supports: None,
                media: None,
            });
            order += 1;
        }
    }
    (rules, order, keyframes)
}

impl Debug for Rule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Rule")
            .field("specificity", &self.specificity)
            .field("order", &self.order)
            .field("decls", &self.decls)
            .finish_non_exhaustive()
    }
}

#[derive(Default)]
struct AttributeSelectors {
    // True when any selector tests the value, in addition to its presence.
    names: HashMap<String, bool>,
}

impl SelectorVisitor for AttributeSelectors {
    type Impl = SelectorImpl;

    fn visit_simple_selector(&mut self, selector: &Component<SelectorImpl>) -> bool {
        let (name, lower, reads_value) = match selector {
            Component::AttributeInNoNamespaceExists {
                local_name,
                local_name_lower,
            } => (local_name, local_name_lower, false),
            Component::AttributeInNoNamespace { local_name, .. } => (local_name, local_name, true),
            Component::AttributeOther(attr) => (
                &attr.local_name,
                &attr.local_name_lower,
                !matches!(attr.operation, ParsedAttrSelectorOperation::Exists),
            ),
            _ => return true,
        };
        for name in [name, lower] {
            let reads = self.names.entry(name.0.to_string()).or_default();
            *reads |= reads_value;
        }
        true
    }

    fn visit_relative_selector_list(&mut self, list: &[RelativeSelector<SelectorImpl>]) -> bool {
        list.iter().all(|relative| relative.selector.visit(self))
    }
}

pub struct StyloEngine {
    rules: Vec<Rule>,
    attribute_selectors: AttributeSelectors,
    /// `@keyframes` from the document stylesheet (+ scoped sheets),
    /// each tagged with its `@media` condition, if any.
    keyframes_all: std::collections::HashMap<String, KeyframesEntry>,
    /// `keyframes_all` filtered to the live media size (rebuilt by
    /// `set_media_size`).
    keyframes: style_core::KeyframesMap,
    /// Component stylesheets keyed by their shadow root.
    scoped: std::collections::HashMap<NodeId, Vec<Rule>>,
    /// Viewport for `@media` evaluation.
    media_size: (f32, f32),
    /// UA dark-mode flag for `prefers-color-scheme`.
    dark_scheme: bool,
    /// Any rule (document or scoped) uses `::before`/`::after` —
    /// pseudo style passes only run then.
    has_pseudo: bool,
    /// `@font-face` declarations from all parsed stylesheets.
    font_faces: Vec<style_core::FontFaceDecl>,
}

impl StyloEngine {
    /// Parse CSS source with Stylo's stylesheet parser (document
    /// scope).
    pub fn new(css: &str) -> Self {
        // `backdrop-filter` is guarded by a Stylo `servo_pref`; we
        // support it natively, so enable parsing before any sheet is
        // read. `filter` itself needs no pref.
        static_prefs::set_pref!("layout.css.backdrop-filter.enabled", true);
        static_prefs::set_pref!("layout.css.has-selector.enabled", true);
        let (rules, keyframes_all, font_faces) = parse_rules(css, 0);
        let mut attribute_selectors = AttributeSelectors::default();
        for rule in &rules {
            rule.selector.visit(&mut attribute_selectors);
        }
        let mut engine = StyloEngine {
            rules,
            attribute_selectors,
            keyframes_all,
            keyframes: style_core::KeyframesMap::new(),
            scoped: std::collections::HashMap::new(),
            media_size: (800.0, 600.0),
            dark_scheme: false,
            has_pseudo: false,
            font_faces,
        };
        engine.rebuild_keyframes_filter();
        engine.refresh_has_pseudo();
        engine
    }

    /// Sorted, unique property names without a Weber value handler.
    /// Scans parsed rules (including inactive rules and shorthand resets),
    /// keyframes, shadow scopes and inline styles on demand. Declarations
    /// rejected by Stylo before the cascade are outside this report.
    pub fn unsupported_properties(&self, doc: &Document) -> Vec<String> {
        let mut missing = std::collections::BTreeSet::new();
        let mut check = |name: &str| {
            if !style_core::property_supported(name) {
                missing.insert(name.to_owned());
            }
        };
        for rule in self.rules.iter().chain(self.scoped.values().flatten()) {
            for decl in &rule.decls {
                check(&decl.name);
            }
        }
        for entry in self.keyframes_all.values() {
            for (_, declarations) in &entry.frames {
                for (name, _) in declarations {
                    check(name);
                }
            }
        }
        let mut nodes = doc.tree_roots();
        while let Some(node) = nodes.pop() {
            nodes.extend_from_slice(doc.children(node));
            if let Some(inline) = doc.element(node).and_then(|el| el.attr("style")) {
                for (name, _) in parse_declarations(inline) {
                    check(&name);
                }
            }
        }
        missing.into_iter().collect()
    }

    /// Recompute the pseudo-selector scan (new engine or new scoped
    /// stylesheet).
    fn refresh_has_pseudo(&mut self) {
        self.has_pseudo = self
            .rules
            .iter()
            .chain(self.scoped.values().flatten())
            .any(|r| {
                r.selector
                    .iter_raw_match_order()
                    .any(|c| matches!(c, selectors::parser::Component::PseudoElement(_)))
            });
    }

    /// Keep the exposed `@keyframes` map to the ones whose `@media`
    /// block currently matches.
    fn rebuild_keyframes_filter(&mut self) {
        self.keyframes = self
            .keyframes_all
            .iter()
            .filter(|(_, e)| {
                e.media
                    .as_ref()
                    .is_none_or(|q| q.matches(self.media_size, self.dark_scheme))
                    && e.supports.as_ref().is_none_or(|c| c.evaluate())
            })
            .map(|(name, e)| (name.clone(), e.frames.clone()))
            .collect();
    }
    /// Parse one selector list (e.g. for `querySelector`-style use).
    pub fn parse_selectors(
        input: &str,
    ) -> Result<SelectorList<SelectorImpl>, cssparser::ParseError<style_traits::StyleParseErrorKind>>
    {
        let url_data: UrlExtraData = url::Url::parse("about:blank").unwrap().into();
        SelectorParser::parse_author_origin_no_namespace(input, &url_data)
    }
}

fn serialize_id(id: style::properties::PropertyDeclarationId<'_>) -> String {
    let mut s = String::new();
    let _ = id.to_css(&mut CssWriter::new(&mut s));
    s
}

// ---- selector matching over our DOM ---------------------------------------

/// Adapter making our arena nodes matchable by stylo's selector engine.
#[derive(Clone, Copy)]
struct El<'a> {
    doc: &'a Document,
    node: NodeId,
    state: &'a StyleState,
    hover_reads: &'a RefCell<HashSet<NodeId>>,
    /// Set when matching against a host's pseudo-element: the
    /// pseudo-element delegates element info to the host but matches
    /// its pseudo component and parents to the host.
    pseudo: Option<style::selector_parser::PseudoElement>,
}

impl<'a> Debug for El<'a> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "El({:?})", self.node)
    }
}

impl<'a> El<'a> {
    fn related(&self, node: NodeId) -> Option<Self> {
        self.doc.is_element(node).then_some(El {
            node,
            pseudo: None,
            ..*self
        })
    }

    fn element(&self) -> &dom::ElementData {
        self.doc.element(self.node).expect("element")
    }
}

impl<'a> Element for El<'a> {
    type Impl = SelectorImpl;

    fn opaque(&self) -> OpaqueElement {
        // Relative selector anchors and caches need the same identity
        // for every wrapper around the element during a style pass.
        OpaqueElement::new(self.element())
    }

    fn parent_element(&self) -> Option<Self> {
        if self.pseudo.is_some() {
            // The pseudo-element's parent is its host.
            return Some(*self).map(|s| El { pseudo: None, ..s });
        }
        self.doc.parent(self.node).and_then(|p| self.related(p))
    }

    fn parent_node_is_shadow_root(&self) -> bool {
        self.doc
            .parent(self.node)
            .is_some_and(|p| matches!(self.doc.kind(p), dom::NodeKind::ShadowRoot))
    }

    fn is_pseudo_element(&self) -> bool {
        self.pseudo.is_some()
    }

    fn containing_shadow_host(&self) -> Option<Self> {
        let root = style_core::scope_of(self.doc, self.node)?;
        self.related(self.doc.shadow_host(root)?)
    }

    fn prev_sibling_element(&self) -> Option<Self> {
        let parent = self.doc.parent(self.node)?;
        let siblings = self.doc.children(parent);
        let pos = siblings.iter().position(|&n| n == self.node)?;
        siblings[..pos].iter().rev().find_map(|&n| self.related(n))
    }

    fn next_sibling_element(&self) -> Option<Self> {
        let parent = self.doc.parent(self.node)?;
        let siblings = self.doc.children(parent);
        let pos = siblings.iter().position(|&n| n == self.node)?;
        siblings[pos + 1..].iter().find_map(|&n| self.related(n))
    }

    fn first_element_child(&self) -> Option<Self> {
        self.doc
            .children(self.node)
            .iter()
            .find_map(|&n| self.related(n))
    }

    fn is_html_element_in_html_document(&self) -> bool {
        true
    }

    fn has_local_name(&self, local_name: &web_atoms::LocalName) -> bool {
        self.element().tag == local_name.as_ref()
    }

    fn has_namespace(&self, ns: &web_atoms::Namespace) -> bool {
        // Our DOM carries no namespaces; treat everything as none.
        ns.as_bytes().is_empty()
    }

    fn is_same_type(&self, other: &Self) -> bool {
        self.element().tag == other.element().tag
    }

    fn attr_matches(
        &self,
        _ns: &NamespaceConstraint<&style::Namespace>,
        local_name: &style::LocalName,
        operation: &AttrSelectorOperation<&style::selector_parser::AttrValue>,
    ) -> bool {
        self.element()
            .attr(&local_name.0)
            .is_some_and(|value| operation.eval_str(value))
    }

    fn match_non_ts_pseudo_class(
        &self,
        pc: &style::selector_parser::NonTSPseudoClass,
        _context: &mut MatchingContext<SelectorImpl>,
    ) -> bool {
        use style::selector_parser::NonTSPseudoClass as Pc;
        // `:hover`/`:active` match the designated element AND its
        // ancestors (Selectors 4 §11.1/§11.2): walk up from the
        // designated node over the composed tree — a hit means `self`
        // is that node or one of its ancestors.
        let ancestor_or_self = |target: Option<dom::NodeId>| {
            let mut cur = target;
            while let Some(n) = cur {
                if n == self.node {
                    return true;
                }
                cur = self.doc.composed_parent(n);
            }
            false
        };
        match pc {
            Pc::Focus => self.state.focused == Some(self.node),
            Pc::Hover => {
                self.hover_reads.borrow_mut().insert(self.node);
                ancestor_or_self(self.state.hovered)
            }
            Pc::FocusWithin => ancestor_or_self(self.state.focused),
            Pc::Link | Pc::AnyLink => {
                matches!(self.element().tag.as_str(), "a" | "area")
                    && self.element().attr("href").is_some()
            }
            Pc::Active => ancestor_or_self(self.state.active),
            Pc::Enabled => !self
                .element()
                .attr("disabled")
                .is_some_and(|v| v != "false"),
            Pc::Disabled => self
                .element()
                .attr("disabled")
                .is_some_and(|v| v != "false"),
            Pc::Checked => self.element().attr("checked").is_some_and(|v| v != "false"),
            _ => false,
        }
    }

    fn match_pseudo_element(
        &self,
        pe: &style::selector_parser::PseudoElement,
        _context: &mut MatchingContext<SelectorImpl>,
    ) -> bool {
        self.pseudo.as_ref() == Some(pe)
    }

    fn apply_selector_flags(&self, _flags: selectors::matching::ElementSelectorFlags) {}

    fn is_link(&self) -> bool {
        matches!(self.element().tag.as_str(), "a" | "area") && self.element().attr("href").is_some()
    }

    fn is_html_slot_element(&self) -> bool {
        self.element().tag == "slot"
    }

    fn assigned_slot(&self) -> Option<Self> {
        let host = self.doc.parent(self.node)?;
        self.related(self.doc.assigned_slot(host, self.node)?)
    }

    fn has_id(&self, id: &style::values::AtomIdent, case: CaseSensitivity) -> bool {
        match self.element().id.as_deref() {
            Some(own) => case.eq(id.0.as_bytes(), own.as_bytes()),
            None => false,
        }
    }

    fn has_class(&self, name: &style::values::AtomIdent, case: CaseSensitivity) -> bool {
        self.element()
            .classes
            .iter()
            .any(|c| case.eq(name.0.as_bytes(), c.as_bytes()))
    }

    fn has_custom_state(&self, _name: &style::values::AtomIdent) -> bool {
        false
    }

    fn imported_part(&self, _name: &style::values::AtomIdent) -> Option<style::values::AtomIdent> {
        None
    }

    fn is_part(&self, name: &style::values::AtomIdent) -> bool {
        style_core::decls::matches_part(self.doc, self.node, &name.0)
    }

    fn is_empty(&self) -> bool {
        self.doc
            .children(self.node)
            .iter()
            .all(|&child| match self.doc.kind(child) {
                dom::NodeKind::Element(_) => false,
                dom::NodeKind::Text(t) => t.is_empty(),
                dom::NodeKind::Document | dom::NodeKind::ShadowRoot => false,
            })
    }

    fn is_root(&self) -> bool {
        self.doc
            .parent(self.node)
            .is_some_and(|p| matches!(self.doc.kind(p), dom::NodeKind::Document))
    }

    fn add_element_unique_hashes(&self, _filter: &mut selectors::bloom::BloomFilter) -> bool {
        false // No bloom filter in use.
    }
}

// ---- cascade --------------------------------------------------------------

impl StyleEngine for StyloEngine {
    fn attribute_affects_selectors(&self, name: &str, presence_changed: bool) -> bool {
        self.attribute_selectors
            .names
            .get(name)
            .is_some_and(|&reads_value| presence_changed || reads_value)
    }

    fn set_media_size(&mut self, width: f32, height: f32) {
        self.media_size = (width, height);
        self.rebuild_keyframes_filter();
    }

    fn try_reuse_styles_for_viewport(&mut self, width: f32, height: f32) -> bool {
        // The cascade only reads media_size for these conditions. Weber
        // keeps viewport lengths symbolic until layout or animation sampling.
        let next = (width, height);
        let unchanged = |query: &style_core::MediaQueryList| {
            query.matches(self.media_size, self.dark_scheme)
                == query.matches(next, self.dark_scheme)
        };
        let rules = self.rules.iter().chain(self.scoped.values().flatten());
        if !rules.filter_map(|rule| rule.media.as_ref()).all(unchanged)
            || !self
                .keyframes_all
                .values()
                .filter_map(|entry| entry.media.as_ref())
                .all(unchanged)
        {
            return false;
        }
        // The filtered keyframe map is still valid.
        self.media_size = next;
        true
    }

    fn set_color_scheme(&mut self, dark: bool) {
        self.dark_scheme = dark;
    }

    fn keyframes(&self) -> &style_core::KeyframesMap {
        &self.keyframes
    }

    fn font_faces(&self) -> &[style_core::FontFaceDecl] {
        &self.font_faces
    }

    fn set_scoped_styles(&mut self, scope: NodeId, css: &str) {
        let start = self.rules.len() as usize + self.scoped.values().map(Vec::len).sum::<usize>();
        let (rules, kf, faces) = parse_rules(css, start);
        for rule in &rules {
            rule.selector.visit(&mut self.attribute_selectors);
        }
        self.font_faces.extend(faces);
        self.keyframes_all.extend(kf);
        self.rebuild_keyframes_filter();
        self.scoped.entry(scope).or_default().extend(rules);
        self.refresh_has_pseudo();
    }

    fn compute_styles_with(&self, doc: &Document, state: &StyleState) -> StyleMap {
        let mut map = StyleMap::default();
        // A host's shadow subtree must precede its light children so
        // assigned nodes can inherit the computed style of their slot.
        let mut stack = vec![doc.root()];
        while let Some(node) = stack.pop() {
            stack.extend(doc.children(node).iter().rev().copied());
            stack.extend(doc.shadow_root(node));
            if !doc.is_element(node) {
                // Shadow roots (and the document node) have no style.
                continue;
            }

            let parent = style_core::inheritance_parent(doc, node).and_then(|p| map.get(p));
            let result = self.cascade_element(doc, node, state, parent);
            map.set_element(node, result);
        }
        map
    }

    fn hover_updates<'a>(
        &self,
        doc: &Document,
        state: &StyleState,
        old_hover: Option<NodeId>,
        styles: &StyleMap,
        base: &dyn Fn(NodeId) -> Option<&'a ComputedStyle>,
    ) -> Option<Vec<(NodeId, ElementStyle)>> {
        let chain = |target| {
            std::iter::successors(target, |&n| doc.composed_parent(n)).collect::<HashSet<_>>()
        };
        let old = chain(old_hover);
        let new = chain(state.hovered);
        // Parents must settle before children, even when both were
        // independently invalidated by different selectors.
        let mut pending = BTreeSet::new();
        for &source in old.symmetric_difference(&new) {
            for node in styles.hover_dependents(source) {
                let depth = std::iter::successors(Some(node), |&n| doc.composed_parent(n)).count();
                pending.insert((depth, node.0));
            }
        }
        let mut updates: Vec<(NodeId, ElementStyle)> = Vec::new();
        let mut indices = HashMap::<NodeId, usize>::new();
        while let Some((depth, id)) = pending.pop_first() {
            let node = NodeId(id);
            let parent = style_core::inheritance_parent(doc, node).and_then(|p| {
                indices
                    .get(&p)
                    .map(|&i| &updates[i].1.style)
                    .or_else(|| base(p))
            });
            let result = self.cascade_element(doc, node, state, parent);
            if !inherited_eq(base(node)?, &result.style) {
                for child in doc
                    .children(node)
                    .iter()
                    .copied()
                    .chain(doc.assigned_nodes(node))
                {
                    if doc.is_element(child) && doc.composed_parent(child) == Some(node) {
                        pending.insert((depth + 1, child.0));
                    }
                }
                if let Some(root) = doc.shadow_root(node) {
                    for &child in doc.children(root) {
                        if doc.is_element(child) {
                            pending.insert((depth + 2, child.0));
                        }
                    }
                }
            }
            indices.insert(node, updates.len());
            updates.push((node, result));
        }
        Some(updates)
    }
}

// Keep propagation and inheritance in lockstep as the supported subset grows.
macro_rules! inherited_fields {
    ($($field:ident),* $(,)?) => {
        fn inherit(style: &mut ComputedStyle, parent: &ComputedStyle) {
            $(style.$field.clone_from(&parent.$field);)*
        }
        fn inherited_eq(a: &ComputedStyle, b: &ComputedStyle) -> bool {
            true $(&& a.$field == b.$field)*
        }
    };
}

inherited_fields!(
    color,
    caret_color,
    font_size,
    font_family,
    font_weight,
    line_height,
    text_align,
    white_space,
    border_collapse,
    border_spacing,
    font_style,
    text_decoration,
    letter_spacing,
    word_spacing,
    text_shadow,
    custom,
    control_style,
    fill,
    fill_opacity,
    fill_rule_evenodd,
    stroke,
    stroke_opacity,
    stroke_width
);

impl StyloEngine {
    fn cascade_element(
        &self,
        doc: &Document,
        node: NodeId,
        state: &StyleState,
        parent: Option<&ComputedStyle>,
    ) -> ElementStyle {
        let reads = RefCell::new(HashSet::new());
        let mut pseudo = None;
        // A shared :has() or nth-of cache can hide another subject's
        // hover reads. Share selector caches only within one subject.
        let mut caches = SelectorCaches::default();
        let mut context = MatchingContext::new(
            MatchingMode::Normal,
            None,
            &mut caches,
            QuirksMode::NoQuirks,
            NeedsSelectorFlags::No,
            MatchingForInvalidation::No,
        );

        let mut style = style_core::ComputedStyle::default();
        // Inherit the subset of properties CSS inherits
        // (through shadow boundaries, from the host). Inheritance
        // is the cascade's weakest source, so it goes FIRST; UA
        // declarations follow (apply_ua_style).
        if let Some(parent_style) = parent {
            inherit(&mut style, parent_style);
        }
        style_core::apply_ua_style(&mut style, doc, node);

        // Collect matching declarations: (specificity, order).
        let el = El {
            doc,
            node,
            state,
            pseudo: None,
            hover_reads: &reads,
        };
        let scope = style_core::scope_of(doc, node);
        let sheet = |scope| match scope {
            None => self.rules.as_slice(),
            Some(sr) => self.scoped.get(&sr).map_or(&[][..], Vec::as_slice),
        };
        let rules = sheet(scope);
        let owner = scope
            .and_then(|sr| doc.shadow_host(sr))
            .and_then(|host| el.related(host));
        let defaults = doc
            .default_style(node)
            .map(parse_declarations)
            .unwrap_or_default();
        let inline = el
            .element()
            .attr("style")
            .map(parse_inline)
            .unwrap_or_default();

        // Match author option rules in the original tree, retaining the
        // popup as the inheritance parent and the row as the ::part target.
        let option = doc.option_source(node).and_then(|id| el.related(id));
        let option_inline = option
            .as_ref()
            .and_then(|source| source.element().attr("style"))
            .map(parse_inline)
            .unwrap_or_default();

        // Shadow contexts are compared before specificity. An inline style
        // belongs to the element's own tree, even when it exposes a part.
        #[derive(Clone, Copy)]
        enum Target {
            Host = -2,
            Slotted = -1,
            Local = 0,
            Part = 1,
        }
        let mut matched = Vec::new();
        let mut collect =
            |subject: El, target: Target, source: Option<NodeId>, host: Option<El>| {
                let rank = target as i8;
                for rule in sheet(source) {
                    let selector = &rule.selector;
                    let eligible = match target {
                        Target::Host => {
                            selector.matches_featureless_host(false)
                                != selectors::parser::MatchesFeaturelessHost::Never
                        }
                        Target::Slotted => selector.is_slotted(),
                        Target::Local => !selector.is_part() && !selector.is_slotted(),
                        Target::Part => selector.is_part(),
                    };
                    if !eligible
                        || rule
                            .media
                            .as_ref()
                            .is_some_and(|q| !q.matches(self.media_size, self.dark_scheme))
                        || rule.supports.as_ref().is_some_and(|c| !c.evaluate())
                    {
                        continue;
                    }
                    if context.with_shadow_host(host, |ctx| {
                        matches_selector(selector, 0, None, subject, ctx)
                    }) {
                        for decl in &rule.decls {
                            let precedence = if decl.important { -rank } else { rank };
                            matched.push((precedence, rule.specificity, rule.order, decl));
                        }
                    }
                }
            };
        if let Some(root) = doc.shadow_root(node) {
            collect(el, Target::Host, Some(root), Some(el));
        }
        if let Some(parent) = el.parent_element()
            && let Some(root) = doc.shadow_root(parent.node)
        {
            // Stylo follows Element::assigned_slot for the slot combinator.
            collect(el, Target::Slotted, Some(root), Some(parent));
        }
        collect(el, Target::Local, scope, owner);
        if el.element().attr("part").is_some()
            && let Some(host) = owner
        {
            let outer = style_core::scope_of(doc, host.node);
            collect(el, Target::Part, outer, host.containing_shadow_host());
        }
        if let Some(source) = option {
            collect(
                source,
                Target::Local,
                style_core::scope_of(doc, source.node),
                source.containing_shadow_host(),
            );
        }
        for decl in option_inline.iter().chain(&inline) {
            matched.push((Target::Local as i8, u32::MAX, 0, decl));
        }
        matched.sort_by_key(|&(rank, spec, order, d)| (d.important, rank, spec, order));

        // Resolve variables from the same cascade before applying values.
        for (name, value) in defaults
            .iter()
            .map(|(n, v)| (n, v))
            .chain(matched.iter().map(|(_, _, _, d)| (&d.name, &d.value)))
        {
            if name.starts_with("--") {
                style.custom.insert(name.clone(), value.clone());
            }
        }
        if style.custom.values().any(|v| v.contains("var(")) {
            let lookups = style.custom.clone();
            for v in style.custom.values_mut() {
                if let Some(resolved) = style_core::decls::substitute_vars(v, &lookups) {
                    *v = resolved;
                }
            }
        }
        for decl in &defaults {
            apply_resolved(&mut style, decl);
        }
        // The visible box can be nested under a label row. Carry declarations
        // through inheritance so hover updates invalidate that path too.
        if let Some(control) = style.control_style.take() {
            if control.target == node {
                apply_declarations(&mut style, &control.declarations);
            } else if owner.is_some_and(|host| host.element().tag == "select")
                && el.element().attr("part") == Some("popup")
                && !style.custom.contains_key("--popup-background")
            {
                // Keep the popup opaque by default, but follow an authored
                // select background when the menu has no separate theme.
                for declaration in &control.declarations {
                    if matches!(declaration.0.as_str(), "background" | "background-color") {
                        apply_declarations(&mut style, std::slice::from_ref(declaration));
                    }
                }
            } else if doc.is_descendant_or_self(control.target, node) {
                style.control_style = Some(control);
            }
        }
        let target = doc.control_box(node);
        let mut decorations = Vec::new();
        for (_, _, _, decl) in matched {
            // Keep positioning, sizing and margins on the host. Explicit
            // ::part() declarations on the control override these defaults.
            let name = decl.name.as_str();
            if target.is_some() && is_control_decoration(name) {
                let value = if decl.value.contains("var(") {
                    let Some(value) =
                        style_core::decls::substitute_vars(&decl.value, &style.custom)
                    else {
                        continue;
                    };
                    value
                } else {
                    decl.value.clone()
                };
                decorations.push((decl.name.clone(), value));
            } else if name == "color" && decl.value.eq_ignore_ascii_case("inherit") {
                style.color = parent.map_or(style_core::Color::BLACK, |p| p.color);
            } else {
                apply_decl(&mut style, decl);
            }
        }
        if let Some(target) = target
            && !decorations.is_empty()
        {
            style.control_style = Some(std::sync::Arc::new(style_core::values::ControlStyle {
                target,
                declarations: decorations,
            }));
        }

        // Pseudo-elements: `::before`/`::after` styles inherit
        // from the host's computed style; their rules match
        // against the pseudo-element parameter (inline styles do
        // NOT apply to pseudos, per css-pseudo-4).
        if self.has_pseudo {
            for (kind, pseudo_arg) in [
                (0u8, style::selector_parser::PseudoElement::Before),
                (1u8, style::selector_parser::PseudoElement::After),
                (2u8, style::selector_parser::PseudoElement::Backdrop),
            ] {
                let pel = El {
                    pseudo: Some(pseudo_arg),
                    ..el
                };
                let mut pmatched: Vec<(u32, usize, &Decl)> = Vec::new();
                for rule in rules {
                    if rule
                        .media
                        .as_ref()
                        .is_some_and(|q| !q.matches(self.media_size, self.dark_scheme))
                        || rule.supports.as_ref().is_some_and(|c| !c.evaluate())
                    {
                        continue;
                    }
                    if context.with_shadow_host(owner, |ctx| {
                        matches_selector(&rule.selector, 0, None, pel, ctx)
                    }) {
                        for decl in &rule.decls {
                            pmatched.push((rule.specificity, rule.order, decl));
                        }
                    }
                }
                if !pmatched.is_empty() {
                    let mut pstyle = style.clone();
                    pstyle.content = style_core::ContentValue::Normal;
                    pmatched.sort_by_key(|&(s, o, _)| (s, o));
                    apply_sorted(&mut pstyle, &pmatched, false);
                    apply_sorted(&mut pstyle, &pmatched, true);
                    resolve_border_widths(&mut pstyle);
                    let ps = pseudo.get_or_insert_with(style_core::PseudoStyles::default);
                    if kind == 0 {
                        ps.before = Some(pstyle);
                    } else if kind == 1 {
                        ps.after = Some(pstyle);
                    } else {
                        ps.backdrop = Some(pstyle);
                    }
                }
            }
        }

        // Keep closed dialogs hidden even when the author sets
        // display (e.g. flex) for the open dialog.
        if let Some(element) = doc.element(node)
            && element.tag == "dialog"
            && matches!(element.attr("open"), None | Some("false"))
        {
            style.display = style_core::Display::None;
        }
        resolve_border_widths(&mut style);
        ElementStyle {
            style,
            pseudo,
            hover_reads: reads.into_inner(),
        }
    }
}

fn is_control_decoration(name: &str) -> bool {
    matches!(name, "background" | "border" | "padding" | "box-shadow")
        || name.starts_with("background-")
        || name.starts_with("border-") && !matches!(name, "border-collapse" | "border-spacing")
        || name.starts_with("padding-")
}

// Resolve after the cascade so declaration order cannot revive a hidden
// edge or erase the specified width of an edge later made visible.
fn resolve_border_widths(style: &mut ComputedStyle) {
    use style_core::BorderStyle::{Hidden, None};
    let w = &mut style.border_width;
    let s = style.border_style;
    for (width, kind) in [
        (&mut w.top, s.top),
        (&mut w.right, s.right),
        (&mut w.bottom, s.bottom),
        (&mut w.left, s.left),
    ] {
        if matches!(kind, None | Hidden) {
            *width = 0.0;
        }
    }
}

fn apply_resolved(style: &mut ComputedStyle, decl: &(String, String)) {
    if decl.0.starts_with("--") {
        return;
    }
    if decl.1.contains("var(") {
        if let Some(value) = style_core::decls::substitute_vars(&decl.1, &style.custom) {
            apply_declarations(style, &[(decl.0.clone(), value)]);
        }
    } else {
        apply_declarations(style, std::slice::from_ref(decl));
    }
}

fn apply_sorted(style: &mut ComputedStyle, matched: &[(u32, usize, &Decl)], important: bool) {
    for (_, _, decl) in matched.iter().filter(|(_, _, d)| d.important == important) {
        apply_decl(style, decl);
    }
}

fn apply_decl(style: &mut ComputedStyle, decl: &Decl) {
    if !decl
        .typed
        .as_ref()
        .is_some_and(|typed| apply_typed(style, typed))
    {
        apply_resolved(style, &(decl.name.clone(), decl.value.clone()));
    }
}

fn parse_inline(css: &str) -> Vec<Decl> {
    parse_declarations(css)
        .into_iter()
        .map(|(name, mut value)| {
            let important = value
                .rsplit_once('!')
                .is_some_and(|(_, suffix)| suffix.trim().eq_ignore_ascii_case("important"));
            if important {
                value.truncate(value.rfind('!').unwrap());
                value.truncate(value.trim_end().len());
            }
            Decl {
                name,
                value,
                important,
                typed: None,
            }
        })
        .collect()
}

// ---- typed value extraction -------------------------------------------------

use style::values::specified::length::LengthUnit;
use style::values::specified::{FontSize, LengthPercentage, Margin, MaxSize, Size};

/// Convert stylo's `<length-percentage>` to ours. Absolute units
/// convert to px; `calc()` and viewport/container units are
/// unsupported (return `None`, leaving the property unchanged).
fn to_length(lp: &LengthPercentage) -> Option<Length> {
    match lp {
        LengthPercentage::Length(ncl) => {
            let v = ncl.unitless_value();
            match ncl.length_unit() {
                LengthUnit::Px => Some(Length::Px(v)),
                LengthUnit::Em => Some(Length::Em(v)),
                LengthUnit::Rem => Some(Length::Rem(v)),
                LengthUnit::Vw => Some(Length::Vw(v)),
                LengthUnit::Vh => Some(Length::Vh(v)),
                LengthUnit::Vmin => Some(Length::Vmin(v)),
                LengthUnit::Vmax => Some(Length::Vmax(v)),
                _ => ncl.to_px_if_absolute().map(Length::Px),
            }
        }
        LengthPercentage::Percentage(p) => Some(Length::Percent(p.get() * 100.0)),
        LengthPercentage::Calc(c) => {
            // Serialize Stylo's calc tree and evaluate our own
            // expression model against it.
            let mut text = String::new();
            if style_traits::ToCss::to_css(&**c, &mut style_traits::CssWriter::new(&mut text))
                .is_ok()
            {
                style_core::parse_calc(&text)
            } else {
                None
            }
        }
    }
}

fn size_to_length(size: &Size) -> Option<Length> {
    match size {
        Size::LengthPercentage(lp) => to_length(&lp.0),
        Size::Auto => Some(Length::Auto),
        _ => None, // min-content / max-content / fit-content: TODO
    }
}

fn max_size_to_length(size: &MaxSize) -> Option<Length> {
    match size {
        MaxSize::LengthPercentage(lp) => to_length(&lp.0),
        MaxSize::None => Some(Length::Auto), // no max: our Auto means unbounded
        _ => None,
    }
}

fn margin_to_length(m: &Margin) -> Option<Length> {
    match m {
        Margin::LengthPercentage(lp) => to_length(lp),
        Margin::Auto => Some(Length::Auto),
        _ => None, // anchor() functions: TODO
    }
}

/// Keyword font sizes → px (the spec's reference table, 16px medium).
fn keyword_size(k: &style::values::specified::FontSizeKeyword) -> Option<f32> {
    use style::values::specified::FontSizeKeyword as K;
    Some(match k {
        K::XXSmall => 9.0,
        K::XSmall => 10.0,
        K::Small => 13.0,
        K::Medium => 16.0,
        K::Large => 18.0,
        K::XLarge => 24.0,
        K::XXLarge => 32.0,
        K::XXXLarge => 48.0,
        _ => return None,
    })
}

/// Apply a stylo declaration to our computed style, typed where we
/// support it. Returns false if the string fallback should handle it.
fn apply_typed(style: &mut ComputedStyle, decl: &style::properties::PropertyDeclaration) -> bool {
    use style::properties::PropertyDeclaration as PD;
    match decl {
        PD::MarginTop(v) => {
            style.margin.top = margin_to_length(v).unwrap_or_else(|| style.margin.top.clone())
        }
        PD::MarginRight(v) => {
            style.margin.right = margin_to_length(v).unwrap_or_else(|| style.margin.right.clone())
        }
        PD::MarginBottom(v) => {
            style.margin.bottom = margin_to_length(v).unwrap_or_else(|| style.margin.bottom.clone())
        }
        PD::MarginLeft(v) => {
            style.margin.left = margin_to_length(v).unwrap_or_else(|| style.margin.left.clone())
        }
        PD::PaddingTop(v) => {
            style.padding.top = to_length(&v.0).unwrap_or_else(|| style.padding.top.clone())
        }
        PD::PaddingRight(v) => {
            style.padding.right = to_length(&v.0).unwrap_or_else(|| style.padding.right.clone())
        }
        PD::PaddingBottom(v) => {
            style.padding.bottom = to_length(&v.0).unwrap_or_else(|| style.padding.bottom.clone())
        }
        PD::PaddingLeft(v) => {
            style.padding.left = to_length(&v.0).unwrap_or_else(|| style.padding.left.clone())
        }
        PD::Width(v) => style.width = size_to_length(v).unwrap_or_else(|| style.width.clone()),
        PD::Height(v) => style.height = size_to_length(v).unwrap_or_else(|| style.height.clone()),
        PD::MinWidth(v) => {
            style.min_width = size_to_length(v).unwrap_or_else(|| style.min_width.clone())
        }
        PD::MinHeight(v) => {
            style.min_height = size_to_length(v).unwrap_or_else(|| style.min_height.clone())
        }
        PD::MaxWidth(v) => {
            style.max_width = max_size_to_length(v).unwrap_or_else(|| style.max_width.clone())
        }
        PD::MaxHeight(v) => {
            style.max_height = max_size_to_length(v).unwrap_or_else(|| style.max_height.clone())
        }
        PD::FontSize(v) => {
            let parent = style.font_size;
            style.font_size = match v {
                FontSize::Length(lp) => {
                    to_length(lp).map_or(parent, |l| l.resolve_font_size(parent))
                }
                FontSize::Smaller => parent * 0.8,
                FontSize::Larger => parent * 1.2,
                FontSize::Keyword(info) => keyword_size(&info.kw).unwrap_or(parent),
                _ => return false,
            };
        }
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use style_core::{Color, Display, Length};

    #[test]
    fn specificity_beats_source_order() {
        let mut doc = Document::new();
        let div = doc.create_element("div");
        doc.set_attribute(div, "id", "main");
        doc.append_child(doc.root(), div);

        let engine = StyloEngine::new("div { background: blue; } #main { background: red; }");
        let map = engine.compute_styles(&doc);
        assert_eq!(map.get(div).unwrap().background, Color::rgb(255, 0, 0));
    }

    #[test]
    fn child_combinator_and_attribute_selector() {
        let mut doc = Document::new();
        let list = doc.create_element("ul");
        let item = doc.create_element("li");
        doc.set_attribute(item, "data-kind", "hot");
        doc.append_child(doc.root(), list);
        doc.append_child(list, item);

        let engine = StyloEngine::new("ul > li[data-kind=hot] { background: green; }");
        let map = engine.compute_styles(&doc);
        assert_eq!(map.get(item).unwrap().background, Color::rgb(0, 128, 0));
    }

    #[test]
    fn important_beats_inline() {
        let mut doc = Document::new();
        let div = doc.create_element("div");
        doc.set_attribute(div, "style", "background: black;");
        doc.append_child(doc.root(), div);

        let engine = StyloEngine::new("div { background: white !important; }");
        let map = engine.compute_styles(&doc);
        assert_eq!(map.get(div).unwrap().background, Color::rgb(255, 255, 255));
    }

    #[test]
    fn shorthand_expands() {
        let mut doc = Document::new();
        let div = doc.create_element("div");
        doc.append_child(doc.root(), div);

        // margin: 1px 2px 3px 4px — four-value shorthand expands;
        // our value layer reads the first value only (documented).
        let engine = StyloEngine::new("div { margin: 4px; border: 2px solid #010203; }");
        let map = engine.compute_styles(&doc);
        let style = map.get(div).unwrap();
        assert_eq!(style.margin.top, Length::Px(4.0));
        assert_eq!(style.border_width.top, 2.0);
        assert_eq!(style.border_color.top, Color::rgb(1, 2, 3));
    }

    #[test]
    fn em_and_absolute_units_extract_typed() {
        let mut doc = Document::new();
        let outer = doc.create_element("div");
        let inner = doc.create_element("p");
        doc.append_child(doc.root(), outer);
        doc.append_child(outer, inner);

        // Stylo resolves `pt` to its own absolute scale; we convert to px.
        let engine = StyloEngine::new(
            "div { font-size: 20px; } p { margin: 1.5em 12pt; font-size: medium; }",
        );
        let map = engine.compute_styles(&doc);
        let style = map.get(inner).unwrap();
        assert_eq!(style.margin.top, Length::Em(1.5));
        assert_eq!(style.margin.right, Length::Px(16.0), "12pt = 16px");
        // `medium` keyword resolves to the 16px reference size.
        assert_eq!(style.font_size, 16.0);
    }

    #[test]
    fn min_max_extract_typed() {
        let mut doc = Document::new();
        let div = doc.create_element("div");
        doc.append_child(doc.root(), div);
        let engine = StyloEngine::new("div { min-width: 100px; max-width: 50%; }");
        let map = engine.compute_styles(&doc);
        let style = map.get(div).unwrap();
        assert_eq!(style.min_width, Length::Px(100.0));
        assert_eq!(style.max_width, Length::Percent(50.0));
    }

    #[test]
    fn calc_extracts_typed_and_resolves_font_size() {
        let mut doc = Document::new();
        let outer = doc.create_element("div");
        let inner = doc.create_element("p");
        doc.append_child(doc.root(), outer);
        doc.append_child(outer, inner);

        let engine = StyloEngine::new(
            "div { font-size: 20px; } p { margin: calc(100% - 20px); font-size: calc(0.5em + 2px); }",
        );
        let map = engine.compute_styles(&doc);
        let style = map.get(inner).unwrap();
        assert!(matches!(style.margin.top, Length::Calc(_)), "typed calc");
        // 0.5 * 20 (parent em) + 2px
        assert_eq!(style.font_size, 12.0);
    }

    #[test]
    fn hover_and_focus_match_state() {
        let mut doc = Document::new();
        let div = doc.create_element("div");
        doc.append_child(doc.root(), div);

        let engine =
            StyloEngine::new("div:hover { background: red; } div:focus { background: blue; }");
        let state = StyleState {
            focused: Some(div),
            hovered: None,
            active: None,
        };
        let map = engine.compute_styles_with(&doc, &state);
        assert_eq!(map.get(div).unwrap().background, Color::rgb(0, 0, 255));

        let state = StyleState {
            focused: None,
            hovered: Some(div),
            active: None,
        };
        let map = engine.compute_styles_with(&doc, &state);
        assert_eq!(map.get(div).unwrap().background, Color::rgb(255, 0, 0));
    }

    #[test]
    fn hover_updates_follow_selector_reads_and_inheritance() {
        let mut doc = Document::new();
        let group = doc.create_element("section");
        let a = doc.create_element("button");
        let b = doc.create_element("span");
        let child = doc.create_element("i");
        let other = doc.create_element("aside");
        doc.append_child(doc.root(), group);
        doc.append_child(group, a);
        doc.append_child(group, b);
        doc.append_child(b, child);
        doc.append_child(doc.root(), other);
        let engine = StyloEngine::new(
            "section:hover { background: red }
             button:hover + span { color: blue }
             section:has(button:hover) span::before { content: 'on' }
             aside:hover { color: red }",
        );
        let mut styles = engine.compute_styles(&doc);
        let mut old = None;
        for target in [Some(a), Some(b), Some(a), None] {
            let state = StyleState {
                hovered: target,
                ..Default::default()
            };
            let updates = engine
                .hover_updates(&doc, &state, old, &styles, &|n| styles.get(n))
                .unwrap();
            assert!(updates.iter().all(|(node, _)| *node != other));
            let expected = engine.compute_styles_with(&doc, &state);
            for (node, update) in updates {
                styles.set_element(node, update);
            }
            for node in [group, a, b, child, other] {
                let actual = styles.get(node).unwrap();
                let full = expected.get(node).unwrap();
                assert_eq!(actual.background, full.background);
                assert_eq!(actual.color, full.color);
                assert_eq!(
                    styles.pseudo(node).is_some(),
                    expected.pseudo(node).is_some()
                );
            }
            assert_eq!(styles.pseudo(b).is_some(), target == Some(a));
            old = target;
        }
    }

    #[test]
    fn moving_between_siblings_skips_shared_ancestors_and_unrelated_branches() {
        let mut doc = Document::new();
        let group = doc.create_element("div");
        doc.append_child(doc.root(), group);
        let buttons: Vec<_> = (0..100)
            .map(|_| {
                let node = doc.create_element("button");
                doc.append_child(group, node);
                node
            })
            .collect();
        let engine = StyloEngine::new(":hover { background: red }");
        let mut state = StyleState {
            hovered: Some(buttons[0]),
            ..Default::default()
        };
        let styles = engine.compute_styles_with(&doc, &state);
        state.hovered = Some(buttons[1]);
        let updates = engine
            .hover_updates(&doc, &state, Some(buttons[0]), &styles, &|n| styles.get(n))
            .unwrap();
        assert_eq!(
            updates.iter().map(|(n, _)| *n).collect::<Vec<_>>(),
            buttons[..2]
        );
    }

    #[test]
    fn hover_and_active_match_ancestors() {
        // Selectors 4: `:hover`/`:active` apply to the designated
        // element AND its ancestors — hovering a child lights up the
        // parent's hover rules.
        let mut doc = Document::new();
        let outer = doc.create_element("div");
        let inner = doc.create_element("span");
        doc.append_child(doc.root(), outer);
        doc.append_child(outer, inner);

        let engine =
            StyloEngine::new("div:hover { background: red; } div:active { border-color: blue; }");
        let state = StyleState {
            focused: None,
            hovered: Some(inner),
            active: None,
        };
        let map = engine.compute_styles_with(&doc, &state);
        assert_eq!(
            map.get(outer).unwrap().background,
            Color::rgb(255, 0, 0),
            "ancestor :hover"
        );

        let state = StyleState {
            focused: None,
            hovered: None,
            active: Some(inner),
        };
        let map = engine.compute_styles_with(&doc, &state);
        assert_eq!(
            map.get(outer).unwrap().border_color.top,
            Color::rgb(0, 0, 255),
            "ancestor :active"
        );

        // The grandparent-less state: hovering the outer does not
        // leak downward to the child.
        let engine = StyloEngine::new("span:hover { background: red; }");
        let state = StyleState {
            focused: None,
            hovered: Some(outer),
            active: None,
        };
        let map = engine.compute_styles_with(&doc, &state);
        assert_ne!(
            map.get(inner).unwrap().background,
            Color::rgb(255, 0, 0),
            "no downward leak"
        );
    }

    #[test]
    fn resize_checks_inactive_scoped_rules_and_keyframes() {
        let mut engine = StyloEngine::new(
            "@media (max-width: 500px) { @keyframes fade { to { opacity: 0; } } }",
        );
        let mut doc = Document::new();
        let host = doc.create_element("div");
        let scope = doc.attach_shadow(host);
        engine.set_scoped_styles(scope, "@media (min-width: 900px) { p { color: red } }");
        assert!(engine.try_reuse_styles_for_viewport(850.0, 600.0));
        assert!(!engine.try_reuse_styles_for_viewport(900.0, 600.0));
        assert!(!engine.try_reuse_styles_for_viewport(500.0, 600.0));
        engine.set_media_size(500.0, 600.0);
        assert!(engine.keyframes().contains_key("fade"));
        assert!(!engine.try_reuse_styles_for_viewport(501.0, 600.0));
    }

    #[test]
    fn media_rules_match_the_live_viewport() {
        let mut doc = Document::new();
        let div = doc.create_element("div");
        doc.append_child(doc.root(), div);

        let mut engine = StyloEngine::new(
            "div { background: red; } \
             @media (min-width: 600px) { div { background: blue; } } \
             @media not (min-width: 600px) { div { border-color: green; } } \
             @media print { div { color: white; } }",
        );
        // Wide: the min-width block wins; the `not` block does not.
        engine.set_media_size(1000.0, 600.0);
        let map = engine.compute_styles(&doc);
        assert_eq!(
            map.get(div).unwrap().background,
            Color::rgb(0, 0, 255),
            "min-width applies wide"
        );
        assert_ne!(
            map.get(div).unwrap().border_color.top,
            Color::rgb(0, 128, 0),
            "not-block off"
        );
        assert_ne!(
            map.get(div).unwrap().color,
            Color::rgb(255, 255, 255),
            "print never matches"
        );

        // Narrow after a resize: base wins, the `not` block kicks in.
        engine.set_media_size(400.0, 600.0);
        let map = engine.compute_styles(&doc);
        assert_eq!(
            map.get(div).unwrap().background,
            Color::rgb(255, 0, 0),
            "narrow: base rule"
        );
        assert_eq!(
            map.get(div).unwrap().border_color.top,
            Color::rgb(0, 128, 0),
            "not-block on"
        );
    }

    #[test]
    fn keyframes_inside_media_blocks_are_gated() {
        let mut engine = StyloEngine::new(
            "@keyframes wide-spin { from { opacity: 0; } to { opacity: 1; } } \
             @media (min-width: 600px) { @keyframes boxed { from { opacity: 0; } to { opacity: 1; } } }",
        );
        engine.set_media_size(1000.0, 600.0);
        assert!(engine.keyframes().contains_key("wide-spin"));
        assert!(
            engine.keyframes().contains_key("boxed"),
            "matches the wide viewport"
        );
        engine.set_media_size(400.0, 600.0);
        assert!(engine.keyframes().contains_key("wide-spin"));
        assert!(
            !engine.keyframes().contains_key("boxed"),
            "gated out when narrow"
        );
    }

    #[test]
    fn display_none_via_pseudo_and_inheritance() {
        let mut doc = Document::new();
        let outer = doc.create_element("div");
        let inner = doc.create_element("span");
        doc.append_child(doc.root(), outer);
        doc.append_child(outer, inner);

        let engine = StyloEngine::new(
            "div { color: purple; font-size: 20px; } span { font-size: 30px; display: none; }",
        );
        let map = engine.compute_styles(&doc);
        // Non-inherited display; inherited color.
        assert_eq!(map.get(inner).unwrap().display, Display::None);
        assert_eq!(map.get(inner).unwrap().color, Color::rgb(128, 0, 128));
        assert_eq!(map.get(inner).unwrap().font_size, 30.0);
        // Parent unaffected by child rules.
        assert_eq!(map.get(outer).unwrap().display, Display::Block);
    }
}

#[cfg(test)]
mod overflow_tests {
    use super::*;
    use dom::Document;

    #[test]
    fn stylo_delivers_overflow_to_value_layer() {
        let mut doc = Document::new();
        let div = doc.create_element("div");
        doc.append_child(doc.root(), div);
        let engine = StyloEngine::new("#feed { overflow-y: auto; overflow: hidden; }");
        let map = engine.compute_styles(&doc);
        // No #feed match here; direct rule:
        let engine = StyloEngine::new("div { overflow-y: auto; }");
        let map = engine.compute_styles(&doc);
        let st = map.get(div).unwrap();
        assert_eq!(
            st.overflow.y,
            style_core::OverflowMode::Auto,
            "stylo overflow-y"
        );
        let engine = StyloEngine::new("div { overflow: hidden; }");
        let map = engine.compute_styles(&doc);
        let st = map.get(div).unwrap();
        assert_eq!(st.overflow.x, style_core::OverflowMode::Hidden);
        assert_eq!(
            st.overflow.y,
            style_core::OverflowMode::Hidden,
            "shorthand sets both"
        );
    }
}
