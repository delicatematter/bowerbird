//! HTML for Adapters: a parsed document and a small selector reader over it, for
//! sites that list in HTML pages. Parsed as browsers do (html5ever), then copied into a
//! tree of our own that is shared across threads and stays read-only.

use std::borrow::Cow;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use html5ever::interface::{ElementFlags, NodeOrText, QuirksMode, TreeSink};
use html5ever::tendril::{StrTendril, TendrilSink as _};
use html5ever::{Attribute, ExpandedName, QualName};
use markup5ever_rcdom::{Handle, NodeData, RcDom};
use rhai::{Array, Dynamic, Engine, EvalAltResult};

use crate::script::check_deadline;

/// Elements deeper than this are left out: real pages nest a few dozen deep, and the
/// limit keeps copying and dropping the tree off the stack's edge.
pub(crate) const MAX_DEPTH: usize = 256;
/// html5ever's tree builder takes time growing with the square of the nesting, so a
/// page nested past this is refused.
pub(crate) const MAX_NESTING: usize = 2_000;
/// Elements one page may make: about 50 MB of them, where a page of 100 rows makes a few
/// thousand.
pub(crate) const MAX_ELEMENTS: usize = 200_000;
/// Attributes one element keeps, the first ones: a real one has under twenty.
const MAX_ELEMENT_ATTRIBUTES: usize = 64;
/// Attributes one page keeps: a page of 4,000 releases in XML has about 120,000.
const MAX_ATTRIBUTES: usize = 500_000;
/// The Script host's wall-time limit cannot stop a host function, so parsing keeps its own.
const PARSE_TIME: Duration = Duration::from_secs(2);
/// Bytes parsed between two looks at the limits. Small, because each `<p>` makes every
/// formatting element left open again.
const PIECE: usize = 256;
/// Longer than any selector an Adapter needs; one built from data would be a bug.
pub(crate) const MAX_SELECTOR: usize = 256;

/// An element of a parsed HTML document (the document itself is `#document`).
#[derive(Debug, Clone)]
pub struct HtmlNode(Arc<Element>);

#[derive(Debug)]
struct Element {
    /// Its place in the document, for putting a selection back in document order.
    order: usize,
    name: String,
    attributes: Vec<(String, String)>,
    children: Vec<Child>,
}

#[derive(Debug)]
enum Child {
    Element(HtmlNode),
    Text(String),
}

pub(crate) fn parse_html(text: &str) -> Result<HtmlNode, Box<EvalAltResult>> {
    check_deadline()?;
    let refused = |why: String| format!("not HTML an adapter can read: {why}").into();
    let started = Instant::now();
    let mut parser = html5ever::parse_document(Counted::default(), html5ever::ParseOpts::default());
    let mut rest = text;
    while !rest.is_empty() {
        let (piece, after) = rest.split_at(rest.floor_char_boundary(PIECE.min(rest.len())));
        rest = after;
        parser.process(piece.into());
        // `html` and `body` stand around whatever the page nests.
        if open_depth(&parser.tokenizer.sink.sink.dom.document) > MAX_NESTING + 2 {
            return Err(refused(format!("nested deeper than {MAX_NESTING}")));
        }
        if parser.tokenizer.sink.sink.elements.get() > MAX_ELEMENTS {
            return Err(refused(format!("more than {MAX_ELEMENTS} elements")));
        }
        if started.elapsed() > PARSE_TIME {
            return Err(refused(format!("not parsed within {PARSE_TIME:?}")));
        }
    }
    let dom = parser.finish();
    let mut order = 0;
    Ok(copy(
        &dom.document,
        "#document".to_owned(),
        Vec::new(),
        0,
        &mut order,
    ))
}

/// [`RcDom`], counting the elements the parser makes: it makes more than the page has
/// tags. A parse error is dropped, as nothing reads one. An `<option>` is not copied into
/// `<selectedcontent>`: the copies would go uncounted. An attribute past
/// [`MAX_ELEMENT_ATTRIBUTES`] or [`MAX_ATTRIBUTES`] is dropped.
#[derive(Default)]
struct Counted {
    dom: RcDom,
    elements: Cell<usize>,
    attributes: Cell<usize>,
}

impl Counted {
    fn kept(&self, mut attributes: Vec<Attribute>, room: usize) -> Vec<Attribute> {
        let taken = self.attributes.get();
        attributes.truncate(room.min(MAX_ATTRIBUTES.saturating_sub(taken)));
        self.attributes.set(taken + attributes.len());
        attributes
    }
}

impl TreeSink for Counted {
    type Handle = Handle;
    type Output = RcDom;
    type ElemName<'a> = ExpandedName<'a>;

    fn create_element(&self, name: QualName, attrs: Vec<Attribute>, flags: ElementFlags) -> Handle {
        self.elements.set(self.elements.get() + 1);
        let attrs = self.kept(attrs, MAX_ELEMENT_ATTRIBUTES);
        self.dom.create_element(name, attrs, flags)
    }

    fn finish(self) -> RcDom {
        self.dom
    }

    fn parse_error(&self, _: Cow<'static, str>) {}

    fn get_document(&self) -> Handle {
        self.dom.get_document()
    }

    fn elem_name<'a>(&'a self, target: &'a Handle) -> ExpandedName<'a> {
        self.dom.elem_name(target)
    }

    fn create_comment(&self, text: StrTendril) -> Handle {
        self.dom.create_comment(text)
    }

    fn create_pi(&self, target: StrTendril, data: StrTendril) -> Handle {
        self.dom.create_pi(target, data)
    }

    fn append(&self, parent: &Handle, child: NodeOrText<Handle>) {
        self.dom.append(parent, child);
    }

    fn append_based_on_parent_node(
        &self,
        element: &Handle,
        prev_element: &Handle,
        child: NodeOrText<Handle>,
    ) {
        self.dom
            .append_based_on_parent_node(element, prev_element, child);
    }

    fn append_doctype_to_document(
        &self,
        name: StrTendril,
        public_id: StrTendril,
        system_id: StrTendril,
    ) {
        self.dom
            .append_doctype_to_document(name, public_id, system_id);
    }

    fn get_template_contents(&self, target: &Handle) -> Handle {
        self.dom.get_template_contents(target)
    }

    fn same_node(&self, x: &Handle, y: &Handle) -> bool {
        self.dom.same_node(x, y)
    }

    fn set_quirks_mode(&self, mode: QuirksMode) {
        self.dom.set_quirks_mode(mode);
    }

    fn append_before_sibling(&self, sibling: &Handle, new_node: NodeOrText<Handle>) {
        self.dom.append_before_sibling(sibling, new_node);
    }

    fn add_attrs_if_missing(&self, target: &Handle, attrs: Vec<Attribute>) {
        let held = match &target.data {
            NodeData::Element { attrs, .. } => attrs.borrow().len(),
            _ => 0,
        };
        let attrs = self.kept(attrs, MAX_ELEMENT_ATTRIBUTES.saturating_sub(held));
        self.dom.add_attrs_if_missing(target, attrs);
    }

    fn remove_from_parent(&self, target: &Handle) {
        self.dom.remove_from_parent(target);
    }

    fn reparent_children(&self, node: &Handle, new_parent: &Handle) {
        self.dom.reparent_children(node, new_parent);
    }

    fn is_mathml_annotation_xml_integration_point(&self, handle: &Handle) -> bool {
        self.dom.is_mathml_annotation_xml_integration_point(handle)
    }
}

/// How deep the last node of the tree sits: where the parser is still adding.
fn open_depth(document: &Handle) -> usize {
    let mut depth = 0;
    let mut at = Rc::clone(document);
    loop {
        let last = at.children.borrow().last().cloned();
        let Some(last) = last else { return depth };
        depth += usize::from(matches!(last.data, NodeData::Element { .. }));
        at = last;
    }
}

fn copy(
    handle: &Handle,
    name: String,
    attributes: Vec<(String, String)>,
    depth: usize,
    order: &mut usize,
) -> HtmlNode {
    let at = *order;
    *order += 1;
    let mut children = Vec::new();
    for child in handle.children.borrow().iter() {
        match &child.data {
            NodeData::Text { contents } => {
                children.push(Child::Text(contents.borrow().to_string()))
            }
            NodeData::Element { name, attrs, .. } if depth < MAX_DEPTH => {
                let attributes = attrs
                    .borrow()
                    .iter()
                    .map(|a| (a.name.local.to_string(), a.value.to_string()))
                    .collect();
                let element = copy(child, name.local.to_string(), attributes, depth + 1, order);
                children.push(Child::Element(element));
            }
            _ => {}
        }
    }
    HtmlNode(Arc::new(Element {
        order: at,
        name,
        attributes,
        children,
    }))
}

impl HtmlNode {
    fn elements(&self) -> impl Iterator<Item = &HtmlNode> {
        self.0.children.iter().filter_map(|child| match child {
            Child::Element(element) => Some(element),
            Child::Text(_) => None,
        })
    }

    fn descendants(&self, found: &mut Vec<HtmlNode>) {
        for child in self.elements() {
            found.push(child.clone());
            child.descendants(found);
        }
    }

    fn attribute(&self, name: &str) -> Option<&str> {
        let found = self.0.attributes.iter().find(|(key, _)| key == name);
        found.map(|(_, value)| value.as_str())
    }

    /// Its text and its descendants', whitespace collapsed; scripts and styles left out.
    fn text(&self) -> String {
        fn gather(node: &HtmlNode, out: &mut String) {
            if matches!(node.0.name.as_str(), "script" | "style") {
                return;
            }
            for child in &node.0.children {
                match child {
                    Child::Text(text) => {
                        out.push(' ');
                        out.push_str(text);
                    }
                    Child::Element(element) => gather(element, out),
                }
            }
        }
        let mut raw = String::new();
        gather(self, &mut raw);
        raw.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    /// Every element below this one that `selector` matches, in document order.
    fn select(&self, selector: &str) -> Result<Vec<HtmlNode>, Box<EvalAltResult>> {
        let list = parse_selector(selector).map_err(|why| -> Box<EvalAltResult> {
            format!("selector {selector:?}: {why}").into()
        })?;
        let mut found = Vec::new();
        for complex in &list {
            found.extend(complex.select(self)?);
        }
        found.sort_by_key(|node| node.0.order);
        found.dedup_by_key(|node| node.0.order);
        Ok(found)
    }
}

/// `a, b`: either.
type SelectorList = Vec<Complex>;

/// `div.row > a[href^="details"]`: compounds joined by combinators, read left to right
/// from the node selected on.
struct Complex {
    first: Compound,
    rest: Vec<(Combinator, Compound)>,
}

#[derive(Clone, Copy)]
enum Combinator {
    Descendant,
    Child,
}

impl Combinator {
    /// Every element it reaches from `nodes`, which are in document order, each once.
    fn reach(self, nodes: &[HtmlNode]) -> Vec<HtmlNode> {
        let mut reached: Vec<HtmlNode> = Vec::new();
        for node in nodes {
            match self {
                Self::Child => reached.extend(node.elements().cloned()),
                // One at or before the last taken sits inside what was taken.
                Self::Descendant => {
                    if reached
                        .last()
                        .is_none_or(|last| last.0.order < node.0.order)
                    {
                        node.descendants(&mut reached);
                    }
                }
            }
        }
        reached
    }
}

#[derive(Default)]
struct Compound {
    tag: Option<String>,
    ids: Vec<String>,
    classes: Vec<String>,
    attributes: Vec<AttributeTest>,
}

struct AttributeTest {
    name: String,
    test: Option<(Operator, String)>,
}

#[derive(Clone, Copy)]
enum Operator {
    Equals,
    Word,
    Prefix,
    Suffix,
    Contains,
}

impl Complex {
    fn select(&self, scope: &HtmlNode) -> Result<Vec<HtmlNode>, Box<EvalAltResult>> {
        check_deadline()?;
        let mut all = Vec::new();
        scope.descendants(&mut all);
        let mut selected: Vec<HtmlNode> =
            all.into_iter().filter(|n| self.first.matches(n)).collect();
        for (combinator, compound) in &self.rest {
            check_deadline()?;
            let mut next = combinator.reach(&selected);
            next.retain(|node| compound.matches(node));
            next.sort_by_key(|node| node.0.order);
            next.dedup_by_key(|node| node.0.order);
            selected = next;
        }
        Ok(selected)
    }
}

impl Compound {
    fn matches(&self, node: &HtmlNode) -> bool {
        let tag = self.tag.as_ref().is_none_or(|tag| node.0.name == *tag);
        let classes = node.attribute("class").unwrap_or_default();
        tag && self
            .ids
            .iter()
            .all(|id| node.attribute("id") == Some(id.as_str()))
            && self
                .classes
                .iter()
                .all(|class| classes.split_whitespace().any(|c| c == class))
            && self.attributes.iter().all(|test| {
                let Some(value) = node.attribute(&test.name) else {
                    return false;
                };
                match &test.test {
                    None => true,
                    Some((Operator::Equals, wanted)) => value == wanted,
                    Some((Operator::Word, wanted)) => {
                        value.split_whitespace().any(|word| word == wanted)
                    }
                    Some((Operator::Prefix, wanted)) => value.starts_with(wanted.as_str()),
                    Some((Operator::Suffix, wanted)) => value.ends_with(wanted.as_str()),
                    Some((Operator::Contains, wanted)) => value.contains(wanted.as_str()),
                }
            })
    }
}

fn is_name(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '-' | '_')
}

/// Tags, `*`, `.class`, `#id`, `[attr]`, `[attr=v]` (also `~=`, `^=`, `$=`, `*=`, the
/// value bare or quoted), joined by a space or `>`, listed with `,`. No pseudo-classes.
fn parse_selector(text: &str) -> Result<SelectorList, String> {
    if text.len() > MAX_SELECTOR {
        return Err(format!("longer than {MAX_SELECTOR} characters"));
    }
    let mut list = Vec::new();
    for part in text.split(',') {
        let mut rest = part.trim();
        if rest.is_empty() {
            return Err("an empty selector".to_owned());
        }
        let (first, after) = compound(rest)?;
        rest = after;
        let mut complex = Complex {
            first,
            rest: Vec::new(),
        };
        while !rest.is_empty() {
            let trimmed = rest.trim_start();
            let combinator = if let Some(after) = trimmed.strip_prefix('>') {
                rest = after.trim_start();
                Combinator::Child
            } else {
                rest = trimmed;
                Combinator::Descendant
            };
            let (next, after) = compound(rest)?;
            complex.rest.push((combinator, next));
            rest = after;
        }
        list.push(complex);
    }
    Ok(list)
}

/// One compound off the front of `text`, and what follows it.
fn compound(text: &str) -> Result<(Compound, &str), String> {
    let mut found = Compound::default();
    let mut rest = text;
    let name_end = |s: &str| s.find(|c: char| !is_name(c)).unwrap_or(s.len());
    if let Some(after) = rest.strip_prefix('*') {
        rest = after;
    } else {
        let end = name_end(rest);
        if end > 0 {
            found.tag = Some(rest[..end].to_ascii_lowercase());
            rest = &rest[end..];
        }
    }
    let mut parts = found.tag.is_some() || rest.len() < text.len();
    while let Some(c) = rest.chars().next() {
        match c {
            '.' | '#' => {
                let end = name_end(&rest[1..]);
                if end == 0 {
                    return Err(format!("a name after {c}"));
                }
                let name = rest[1..=end].to_owned();
                if c == '.' {
                    found.classes.push(name);
                } else {
                    found.ids.push(name);
                }
                rest = &rest[end + 1..];
            }
            '[' => {
                let close = rest.find(']').ok_or("an unclosed [")?;
                found.attributes.push(attribute_test(&rest[1..close])?);
                rest = &rest[close + 1..];
            }
            ' ' | '\t' | '\n' | '>' => break,
            other => return Err(format!("{other:?} is not supported")),
        }
        parts = true;
    }
    if !parts {
        return Err("nothing to match".to_owned());
    }
    Ok((found, rest))
}

fn attribute_test(inside: &str) -> Result<AttributeTest, String> {
    let inside = inside.trim();
    let Some(at) = inside.find(['=', '~', '^', '$', '*']) else {
        if inside.is_empty() || !inside.chars().all(is_name) {
            return Err(format!("[{inside}] is not an attribute"));
        }
        return Ok(AttributeTest {
            name: inside.to_ascii_lowercase(),
            test: None,
        });
    };
    let name = inside[..at].trim();
    let (operator, value) = match &inside[at..] {
        rest if rest.starts_with('=') => (Operator::Equals, &rest[1..]),
        rest if rest.starts_with("~=") => (Operator::Word, &rest[2..]),
        rest if rest.starts_with("^=") => (Operator::Prefix, &rest[2..]),
        rest if rest.starts_with("$=") => (Operator::Suffix, &rest[2..]),
        rest if rest.starts_with("*=") => (Operator::Contains, &rest[2..]),
        _ => return Err(format!("[{inside}]: an unknown operator")),
    };
    let value = value.trim();
    let unquoted = ['"', '\'']
        .iter()
        .find_map(|q| value.strip_prefix(*q).and_then(|v| v.strip_suffix(*q)))
        .unwrap_or(value);
    if name.is_empty() || !name.chars().all(is_name) {
        return Err(format!("[{inside}] is not an attribute"));
    }
    Ok(AttributeTest {
        name: name.to_ascii_lowercase(),
        test: Some((operator, unquoted.to_owned())),
    })
}

fn or_unit(text: String) -> Dynamic {
    if text.is_empty() {
        Dynamic::UNIT
    } else {
        text.into()
    }
}

pub(crate) fn register_html(engine: &mut Engine) {
    engine
        .register_type_with_name::<HtmlNode>("HtmlNode")
        .register_get("name", |node: &mut HtmlNode| node.0.name.clone())
        .register_fn(
            "select",
            |node: &mut HtmlNode, selector: &str| -> Result<Array, Box<EvalAltResult>> {
                Ok(node
                    .select(selector)?
                    .into_iter()
                    .map(Dynamic::from)
                    .collect())
            },
        )
        .register_fn(
            "first",
            |node: &mut HtmlNode, selector: &str| -> Result<Dynamic, Box<EvalAltResult>> {
                let first = node.select(selector)?.into_iter().next();
                Ok(first.map_or(Dynamic::UNIT, Dynamic::from))
            },
        )
        .register_fn("text", |node: &mut HtmlNode| or_unit(node.text()))
        .register_fn(
            "text",
            |node: &mut HtmlNode, selector: &str| -> Result<Dynamic, Box<EvalAltResult>> {
                let first = node.select(selector)?.into_iter().next();
                Ok(first.map_or(Dynamic::UNIT, |first| or_unit(first.text())))
            },
        )
        .register_fn("attr", |node: &mut HtmlNode, name: &str| {
            node.attribute(name)
                .map_or(Dynamic::UNIT, |value| value.to_owned().into())
        })
        .register_fn(
            "attr",
            |node: &mut HtmlNode,
             selector: &str,
             name: &str|
             -> Result<Dynamic, Box<EvalAltResult>> {
                let first = node.select(selector)?.into_iter().next();
                Ok(first
                    .and_then(|first| first.attribute(name).map(str::to_owned))
                    .map_or(Dynamic::UNIT, Dynamic::from))
            },
        );
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = r#"<!DOCTYPE html><html><body>
        <div id="list" class="torrents">
          <div class="row new"><a class="title" href="details.php?id=1">Dune.2021</a>
            <span class="size">1.4 GiB</span><td>stray</td></div>
          <div class="row"><a class="title" href="details.php?id=2" title="B">B</a>
            <p><a href="https://imdb.example/title/tt1">IMDb</a></p></div>
          <script>var x = "not text";</script>
        </div>
        <form><input type="hidden" name="token" value='t0k'></form>"#;

    fn names(nodes: &[HtmlNode]) -> Vec<String> {
        nodes.iter().map(HtmlNode::text).collect()
    }

    #[test]
    fn selectors_read_a_page_in_document_order() {
        let doc = parse_html(PAGE).unwrap();
        let rows = doc.select("#list > div.row").unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(
            names(&doc.select("div.row a.title, .row.new .size").unwrap()),
            ["Dune.2021", "1.4 GiB", "B"]
        );
        assert_eq!(
            names(
                &rows[1]
                    .select(r#"a[href*="imdb.example/title/tt"]"#)
                    .unwrap()
            ),
            ["IMDb"]
        );
        let token = doc.select("input[type=hidden][name='token']").unwrap();
        assert_eq!(token[0].attribute("value"), Some("t0k"));
        assert_eq!(doc.select("a[href^=details]").unwrap().len(), 2);
        assert_eq!(doc.select("[title]").unwrap().len(), 1);
        assert_eq!(doc.select("div > p > a").unwrap().len(), 1);
        assert!(!doc.text().contains("not text"));
    }

    /// A tree in one line: `a[href=x]("text" b)`.
    fn outline(node: &HtmlNode) -> String {
        let inside: Vec<String> = node
            .0
            .children
            .iter()
            .map(|child| match child {
                Child::Text(text) => format!("{text:?}"),
                Child::Element(element) => outline(element),
            })
            .collect();
        let attributes: String = node
            .0
            .attributes
            .iter()
            .map(|(k, v)| format!("[{k}={v}]"))
            .collect();
        let name = format!("{}{attributes}", node.0.name);
        if inside.is_empty() {
            name
        } else {
            format!("{name}({})", inside.join(" "))
        }
    }

    /// What html5ever moves while it repairs a page lands where a browser puts it.
    #[test]
    fn broken_pages_are_repaired_as_a_browser_does() {
        for (page, tree) in [
            (
                r#"<table><tr><td>1<td>2<tr><td>3</table>"#,
                r#"html(head body(table(tbody(tr(td("1") td("2")) tr(td("3"))))))"#,
            ),
            (
                r#"<table>lost<tr><td>1</td>more</tr></table>"#,
                r#"html(head body("lostmore" table(tbody(tr(td("1"))))))"#,
            ),
            (
                r#"<table><a href=x>A<tr><td>1</table>B"#,
                r#"html(head body(a[href=x]("A") table(tbody(tr(td("1")))) a[href=x]("B")))"#,
            ),
            (
                r#"<table><tr><div>row</div><td>1</table>"#,
                r#"html(head body(div("row") table(tbody(tr(td("1"))))))"#,
            ),
            (
                r#"<table><tr><td><table><tr><td>in</table>out</table>"#,
                r#"html(head body(table(tbody(tr(td(table(tbody(tr(td("in")))) "out"))))))"#,
            ),
            (
                r#"<table><form><input type=hidden name=t><tr><td>1</form></table>"#,
                r#"html(head body(table(form input[type=hidden][name=t] tbody(tr(td("1"))))))"#,
            ),
            (
                r#"<b>1<p>2</b>3</p>"#,
                r#"html(head body(b("1") p(b("2") "3")))"#,
            ),
            (
                r#"<a href=x>1<div>2<a href=y>3</div>4"#,
                r#"html(head body(a[href=x]("1") div(a[href=x]("2") a[href=y]("3")) a[href=y]("4")))"#,
            ),
            (
                r#"<b><table><td>1</b>2</table>3"#,
                r#"html(head body(b(table(tbody(tr(td("12")))) "3")))"#,
            ),
            (r#"one<!-- c -->two"#, r#"html(head body("one" "two"))"#),
            (
                r#"<body id=a><body id=b class=c>1"#,
                r#"html(head body[id=a][class=c]("1"))"#,
            ),
            (
                r#"<template><p>1</template><p>2"#,
                r#"html(head(template) body(p("2")))"#,
            ),
            (
                r#"<select><option>1<option selected>2</select>"#,
                r#"html(head body(select(option("1") option[selected=]("2"))))"#,
            ),
            (
                r#"<svg><title>1</title><p>2"#,
                r#"html(head body(svg(title("1")) p("2")))"#,
            ),
        ] {
            let document = parse_html(page).unwrap();
            assert_eq!(outline(&document), format!("#document({tree})"), "{page}");
        }
    }

    #[test]
    fn an_element_under_many_matches_is_reached_once() {
        let page = "<div>".repeat(200) + "<i></i>".repeat(1_000).as_str();
        let doc = parse_html(&page).unwrap();
        let divs = doc.select("div").unwrap();
        assert_eq!(divs.len(), 200);
        assert_eq!(Combinator::Descendant.reach(&divs).len(), 199 + 1_000);
        assert_eq!(doc.select("div div i").unwrap().len(), 1_000);
    }

    #[test]
    fn unsupported_selectors_say_why() {
        let doc = parse_html(PAGE).unwrap();
        for (selector, why) in [
            ("a:first-child", "':' is not supported"),
            ("div, ", "an empty selector"),
            ("a[href", "an unclosed ["),
            ("a[href|=x]", "[href|=x] is not an attribute"),
            ("div. x", "a name after ."),
        ] {
            let error = doc.select(selector).err().unwrap().to_string();
            assert!(error.contains(why), "{selector}: {error}");
        }
    }

    /// Its nesting is no fault; the attributes of one tag are compared with each other.
    #[test]
    fn a_page_slow_to_parse_is_given_up() {
        let attributes: String = (0..400_000).map(|i| format!("a{i} ")).collect();
        let error = parse_html(&format!("<a {attributes}>")).err().unwrap();
        assert!(error.to_string().contains("not parsed within"), "{error}");
    }

    #[test]
    fn attributes_past_the_limits_are_ignored() {
        fn count(node: &HtmlNode) -> usize {
            node.0.attributes.len() + node.elements().map(count).sum::<usize>()
        }
        let named = |from: usize, to: usize| -> String {
            (from..to).map(|i| format!(" a{i}={i}")).collect()
        };
        let page = format!("<html{}><i{}>x</i>", named(0, 60), named(0, 100));
        let doc = parse_html(&format!("{page}<html{}>", named(60, 100))).unwrap();
        let last = |tag: &str| {
            let element = &doc.select(tag).unwrap()[0];
            (
                element.0.attributes.len(),
                element.attribute("a63").is_some(),
            )
        };
        assert_eq!(last("i"), (64, true));
        assert_eq!(
            last("html"),
            (64, true),
            "a second <html> adds to the first"
        );

        // Every paragraph opens the ten formatting elements again.
        let open: String = (0..10)
            .map(|i| format!("<b x{i}{}>", named(0, 70)))
            .collect();
        let page = format!("<p>{open}</p>{}", "<p>x</p>".repeat(1_000));
        let kept = count(&parse_html(&page).unwrap());
        assert_eq!(kept, MAX_ATTRIBUTES);
    }

    #[test]
    fn a_page_of_too_many_elements_is_refused() {
        let kept = "<i></i>".repeat(100_000);
        assert!(parse_html(&kept).is_ok());
        // Every paragraph opens the 1,000 formatting elements again.
        let open: String = (0..1_000).map(|i| format!("<b a{i}>")).collect();
        let page = format!("<p>{open}</p>{}", "<p>x</p>".repeat(1_000));
        assert!(page.len() < 20_000, "a small page");
        let error = parse_html(&page).err().unwrap();
        assert!(
            error.to_string().contains("more than 200000 elements"),
            "{error}"
        );
    }

    #[test]
    fn deep_nesting_is_cut_or_refused() {
        let deep = "<div>".repeat(MAX_NESTING);
        let doc = parse_html(&deep).unwrap();
        assert_eq!(
            doc.select("div").unwrap().len(),
            MAX_DEPTH - 2,
            "under html, body"
        );
        let sloppy = "<ul><li><p>a".repeat(10_000);
        assert!(parse_html(&sloppy).is_err(), "ul is counted");
        let rows = "<tr><td>a<td>b".repeat(10_000);
        assert!(parse_html(&rows).is_ok());
        for open in ["<rb>", "<rt>", "<rp>", "<optgroup>"] {
            assert!(parse_html(&open.repeat(100_000)).is_err(), "{open}");
        }
        let stray = "<div></z>".repeat(10_000);
        assert!(parse_html(&stray).is_err(), "</z> closes no div");
        let error = parse_html(&"<span>".repeat(100_000)).err().unwrap();
        assert!(
            error.to_string().contains("nested deeper than 2000"),
            "{error}"
        );
    }
}
