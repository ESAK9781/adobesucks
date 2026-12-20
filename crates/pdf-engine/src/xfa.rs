//! XFA detection and XFA-to-standard-PDF conversion.
//!
//! [`convert_xfa_to_standard_pdf`] renders the XFA `template` packet itself
//! (merged with `datasets` data) into a brand-new static PDF with real
//! AcroForm fields, completely discarding the `/XFA` entry:
//!
//! * `<pageArea>` / `<medium>` / `<contentArea>` define the page geometry.
//! * `<subform>` containers support `layout="position"` (absolute `x`/`y`)
//!   and the flowed layouts `tb`, `lr-tb`, `rl-tb`, `table` and `row`, with
//!   automatic page breaks and `<break>` / `<breakBefore>` / `<breakAfter>`.
//! * `<draw>` elements render static text (with `<font>` and `<para>`
//!   alignment and word-wrapping), lines, rectangles and arcs.
//! * `<field>` elements render their caption and box and become interactive
//!   AcroForm fields (text, checkbox, radio via `<exclGroup>`, dropdown,
//!   list box, unsigned signature), with values bound from `<datasets>`.
//! * Repeating subforms (`<occur max=...>`) are instantiated once per data
//!   record.

use crate::pages::{as_dict_any, dict_get, dict_get_dict, helvetica_text_width, resolve, winansi_bytes, wrap_text_lines};
use crate::types::*;
use lopdf::{Document, Object};
use pdf_writer::{Content, Finish, Name, Pdf, Rect, Ref, Str};
use roxmltree::Node;
use std::collections::HashMap;

// ---------------------------------------------------------------------------
// Packet extraction
// ---------------------------------------------------------------------------

fn xfa_object(doc: &Document) -> Option<&Object> {
    let cat = doc.catalog().ok()?;
    let acro = dict_get_dict(doc, cat, b"AcroForm")?;
    dict_get(doc, acro, b"XFA")
}

fn stream_bytes(doc: &Document, obj: &Object) -> Option<Vec<u8>> {
    match resolve(doc, obj) {
        Object::Stream(s) => Some(s.decompressed_content().unwrap_or_else(|_| s.content.clone())),
        _ => None,
    }
}

fn strip_bom(s: &str) -> &str {
    s.trim_start_matches('\u{feff}').trim_start()
}

fn parse_xml(text: &str) -> Option<roxmltree::Document<'_>> {
    let opts = roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() };
    roxmltree::Document::parse_with_options(strip_bom(text), opts).ok()
}

/// All XFA packets as `(name, raw xml bytes)`, in document order.
pub(crate) fn xfa_packets(doc: &Document) -> Vec<(String, Vec<u8>)> {
    let Some(xfa) = xfa_object(doc) else {
        return Vec::new();
    };
    match xfa {
        Object::Array(arr) => {
            let mut out = Vec::new();
            for pair in arr.chunks(2) {
                if pair.len() < 2 {
                    break;
                }
                let name = crate::pages::obj_text(doc, &pair[0]).unwrap_or_default();
                if let Some(bytes) = stream_bytes(doc, &pair[1]) {
                    out.push((name, bytes));
                }
            }
            out
        }
        other => {
            let Some(bytes) = stream_bytes(doc, other) else {
                return Vec::new();
            };
            let text = String::from_utf8_lossy(&bytes).into_owned();
            let mut out = Vec::new();
            if let Some(xml) = parse_xml(&text) {
                let src = strip_bom(&text);
                for child in xml.root_element().children().filter(Node::is_element) {
                    let range = child.range();
                    out.push((child.tag_name().name().to_string(), src.as_bytes()[range].to_vec()));
                }
            }
            if out.is_empty() {
                out.push(("xdp".to_string(), bytes));
            }
            out
        }
    }
}

/// XML text of the named packet. Falls back to locating the element inside the
/// assembled XDP document (all packets concatenated).
fn packet_xml(packets: &[(String, Vec<u8>)], name: &str) -> Option<String> {
    for (n, bytes) in packets {
        if n == name {
            let text = String::from_utf8_lossy(bytes).into_owned();
            if parse_xml(&text).is_some() {
                return Some(text);
            }
        }
    }
    let joined: Vec<u8> = packets.iter().flat_map(|(_, b)| b.iter().copied()).collect();
    let text = String::from_utf8_lossy(&joined).into_owned();
    let xml = parse_xml(&text)?;
    let node = xml.descendants().find(|n| n.is_element() && n.tag_name().name() == name)?;
    let src = strip_bom(&text);
    Some(src[node.range()].to_string())
}

fn is_flowed(layout: Option<&str>) -> bool {
    matches!(layout, Some("tb" | "lr-tb" | "rl-tb" | "table" | "row"))
}

/// Detect XFA and gather diagnostics.
pub fn inspect_xfa(doc: &Document) -> XfaInfo {
    let mut info = XfaInfo::default();
    if xfa_object(doc).is_none() {
        return info;
    }
    info.is_xfa = true;
    let packets = xfa_packets(doc);
    info.packet_names = packets.iter().map(|(n, _)| n.clone()).collect();

    let mut dynamic = doc
        .catalog()
        .ok()
        .and_then(|c| dict_get(doc, c, b"NeedsRendering"))
        .map(|o| matches!(o, Object::Boolean(true)))
        .unwrap_or(false);
    if let Some(acro) = doc.catalog().ok().and_then(|c| dict_get_dict(doc, c, b"AcroForm"))
        && crate::pages::dict_get_name(doc, acro, b"DynamicRender").as_deref() == Some(b"Required") {
            dynamic = true;
        }
    if let Some(cfg) = packet_xml(&packets, "config")
        && let Some(xml) = parse_xml(&cfg)
            && xml
                .descendants()
                .any(|n| n.tag_name().name() == "dynamicRender" && n.text().map(str::trim) == Some("required"))
            {
                dynamic = true;
            }
    if let Some(tpl) = packet_xml(&packets, "template")
        && let Some(xml) = parse_xml(&tpl) {
            info.field_count = xml.descendants().filter(|n| n.is_element() && n.tag_name().name() == "field").count();
            // Flowed subforms imply a dynamic form whose layout must be computed.
            if xml
                .descendants()
                .any(|n| n.tag_name().name() == "subform" && is_flowed(n.attribute("layout")))
            {
                dynamic = true;
            }
        }
    info.is_dynamic_xfa = dynamic;
    info
}

// ---------------------------------------------------------------------------
// Units, colors, small XML helpers
// ---------------------------------------------------------------------------

/// Parse an XFA measurement into points. `default_factor` applies when no unit
/// suffix is present (inches for lengths, points for font sizes).
fn parse_measure_with(s: &str, default_factor: f32) -> Option<f32> {
    let s = s.trim();
    let split = s.find(|c: char| c.is_ascii_alphabetic()).unwrap_or(s.len());
    let (num, unit) = s.split_at(split);
    let v: f32 = num.trim().parse().ok()?;
    let factor = match unit.trim() {
        "" => default_factor,
        "in" => 72.0,
        "mm" => 72.0 / 25.4,
        "cm" => 72.0 / 2.54,
        "pt" => 1.0,
        "mp" => 0.001,
        "pc" => 12.0,
        _ => return None,
    };
    Some(v * factor)
}

pub(crate) fn parse_measure(s: &str) -> Option<f32> {
    parse_measure_with(s, 72.0)
}

fn attr_measure(n: Node, key: &str) -> Option<f32> {
    n.attribute(key).and_then(parse_measure)
}

fn child<'a, 'i>(n: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    n.children().find(|c| c.is_element() && c.tag_name().name() == name)
}

fn elem_children<'a, 'i>(n: Node<'a, 'i>) -> impl Iterator<Item = Node<'a, 'i>> {
    n.children().filter(Node::is_element)
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Rgb(f32, f32, f32);

const BLACK: Rgb = Rgb(0.0, 0.0, 0.0);

fn parse_color(n: Node) -> Option<Rgb> {
    let v = child(n, "color")?.attribute("value")?;
    let parts: Vec<f32> = v.split(',').filter_map(|p| p.trim().parse().ok()).collect();
    (parts.len() >= 3).then(|| Rgb(parts[0] / 255.0, parts[1] / 255.0, parts[2] / 255.0))
}

/// Text content of a value-like element (`text`, `exData` rich text, numbers...).
fn value_text(n: Node) -> String {
    if n.tag_name().name() == "exData" {
        let mut out = String::new();
        collect_rich_text(n, &mut out);
        return out.trim_end_matches('\n').to_string();
    }
    n.descendants().filter(Node::is_text).filter_map(|t| t.text()).collect::<String>()
}

fn collect_rich_text(n: Node, out: &mut String) {
    for c in n.children() {
        if c.is_text() {
            let t = c.text().unwrap_or("");
            let collapsed: String = t.split_whitespace().collect::<Vec<_>>().join(" ");
            if !collapsed.is_empty() {
                if !out.is_empty() && !out.ends_with(['\n', ' ']) && t.starts_with(char::is_whitespace) {
                    out.push(' ');
                }
                out.push_str(&collapsed);
            }
        } else if c.is_element() {
            let tag = c.tag_name().name();
            if tag == "br" {
                out.push('\n');
                continue;
            }
            collect_rich_text(c, out);
            if matches!(tag, "p" | "div" | "li") && !out.ends_with('\n') {
                out.push('\n');
            }
        }
    }
}

/// First element child of `<value>`.
fn value_elem<'a, 'i>(n: Node<'a, 'i>) -> Option<Node<'a, 'i>> {
    child(n, "value").and_then(|v| elem_children(v).next())
}

fn presence(n: Node) -> &'static str {
    match n.attribute("presence") {
        Some("hidden") => "hidden",
        Some("inactive") => "hidden",
        Some("invisible") => "invisible",
        _ => "visible",
    }
}

// ---------------------------------------------------------------------------
// Data binding
// ---------------------------------------------------------------------------

#[derive(Debug, Default, Clone)]
struct DataNode {
    name: String,
    text: String,
    children: Vec<DataNode>,
}

impl DataNode {
    fn from_xml(n: Node) -> DataNode {
        let children: Vec<DataNode> = elem_children(n).map(DataNode::from_xml).collect();
        let text = if children.is_empty() {
            n.descendants().filter(Node::is_text).filter_map(|t| t.text()).collect::<String>().trim().to_string()
        } else {
            String::new()
        };
        DataNode { name: n.tag_name().name().to_string(), text, children }
    }

    fn child(&self, name: &str) -> Option<&DataNode> {
        self.children.iter().find(|c| c.name == name)
    }

    fn children_named(&self, name: &str) -> Vec<&DataNode> {
        self.children.iter().filter(|c| c.name == name).collect()
    }

    fn walk(&self, path: &mut Vec<String>, by_path: &mut HashMap<String, String>, by_leaf: &mut HashMap<String, String>) {
        for c in &self.children {
            path.push(c.name.clone());
            if c.children.is_empty() {
                by_path.entry(path.join(".")).or_insert_with(|| c.text.clone());
                by_leaf.entry(c.name.clone()).or_insert_with(|| c.text.clone());
            } else {
                c.walk(path, by_path, by_leaf);
            }
            path.pop();
        }
    }
}

/// Hierarchical + flat lookup over `<xfa:datasets><xfa:data>`.
#[derive(Debug, Default)]
struct Binder {
    root: DataNode,
    by_path: HashMap<String, String>,
    by_leaf: HashMap<String, String>,
}

impl Binder {
    fn from_datasets(xml: Option<&str>) -> Binder {
        let root = xml
            .and_then(parse_xml)
            .and_then(|d| {
                d.descendants()
                    .find(|n| n.is_element() && n.tag_name().name() == "data")
                    .map(DataNode::from_xml)
            })
            .unwrap_or_default();
        let mut by_path = HashMap::new();
        let mut by_leaf = HashMap::new();
        root.walk(&mut Vec::new(), &mut by_path, &mut by_leaf);
        Binder { root, by_path, by_leaf }
    }

    /// Resolve a `bind ref` SOM expression (`$.a.b`, `$record.a.b`, `$data.a`).
    fn resolve_ref<'d>(&'d self, r: &str, ctx: &'d DataNode) -> Option<&'d DataNode> {
        let r = r.trim();
        let (mut node, rest) = if let Some(rest) = r.strip_prefix("$record") {
            (self.root.children.first().unwrap_or(&self.root), rest)
        } else if let Some(rest) = r.strip_prefix("$data") {
            (&self.root, rest)
        } else if let Some(rest) = r.strip_prefix('$') {
            (ctx, rest)
        } else {
            (ctx, r)
        };
        for seg in rest.split('.').filter(|s| !s.is_empty()) {
            let seg = seg.split('[').next().unwrap_or(seg);
            node = node.child(seg)?;
        }
        Some(node)
    }

    /// Value for a field named `name` in data context `ctx` with named
    /// subform `scope` path.
    fn value_for(&self, field: Node, name: &str, ctx: &DataNode, scope: &[String]) -> Option<String> {
        if let Some(bind) = child(field, "bind") {
            match bind.attribute("match") {
                Some("none") => return None,
                Some("global") => return self.by_leaf.get(name).cloned(),
                Some("dataRef") => {
                    return bind.attribute("ref").and_then(|r| self.resolve_ref(r, ctx)).map(|n| n.text.clone());
                }
                _ => {}
            }
        }
        if let Some(n) = ctx.child(name).filter(|n| n.children.is_empty()) {
            return Some(n.text.clone());
        }
        let mut path: Vec<&str> = scope.iter().map(String::as_str).collect();
        path.push(name);
        for start in 0..path.len() {
            if let Some(v) = self.by_path.get(&path[start..].join(".")) {
                return Some(v.clone());
            }
        }
        self.by_leaf.get(name).cloned()
    }
}

// ---------------------------------------------------------------------------
// Layout model
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq)]
enum FontKey {
    Regular,
    Bold,
    Italic,
    BoldItalic,
}

impl FontKey {
    fn res_name(self) -> &'static [u8] {
        match self {
            FontKey::Regular => b"F1",
            FontKey::Bold => b"F2",
            FontKey::Italic => b"F3",
            FontKey::BoldItalic => b"F4",
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct TextStyle {
    size: f32,
    font: FontKey,
    color: Rgb,
    h_align: u8,
    v_align: u8,
}

impl Default for TextStyle {
    fn default() -> Self {
        TextStyle { size: 10.0, font: FontKey::Regular, color: BLACK, h_align: 0, v_align: 0 }
    }
}

#[derive(Debug, Clone)]
struct FieldSpec {
    name: String,
    kind: FormFieldKind,
    value: Option<String>,
    options: Vec<String>,
    checked: bool,
    export: Option<String>,
    multiline: bool,
    font_size: f32,
    tooltip: Option<String>,
}

#[derive(Debug, Clone)]
enum Kind {
    Text { lines: Vec<String>, style: TextStyle },
    Line { from: (f32, f32), to: (f32, f32), width: f32, color: Rgb },
    Shape { fill: Option<Rgb>, stroke: Option<(Rgb, f32)>, ellipse: bool },
    Field(Box<FieldSpec>),
}

/// A positioned element; `x`/`y` are top-left in XFA space (y grows down).
#[derive(Debug, Clone)]
struct Item {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    kind: Kind,
}

#[derive(Debug, Clone, Default)]
struct Block {
    w: f32,
    h: f32,
    items: Vec<Item>,
}

impl Block {
    fn translated(mut self, dx: f32, dy: f32) -> Vec<Item> {
        for it in &mut self.items {
            it.x += dx;
            it.y += dy;
        }
        self.items
    }
}

fn parse_font(n: Option<Node>, base: TextStyle) -> TextStyle {
    let mut st = base;
    if let Some(f) = n {
        if let Some(sz) = f.attribute("size").and_then(|s| parse_measure_with(s, 1.0))
            && sz > 0.0 {
                st.size = sz;
            }
        let bold = f.attribute("weight") == Some("bold");
        let italic = f.attribute("posture") == Some("italic");
        st.font = match (bold, italic) {
            (true, true) => FontKey::BoldItalic,
            (true, false) => FontKey::Bold,
            (false, true) => FontKey::Italic,
            _ => FontKey::Regular,
        };
        if let Some(c) = child(f, "fill").and_then(parse_color) {
            st.color = c;
        }
    }
    st
}

fn parse_para(n: Option<Node>, mut st: TextStyle) -> TextStyle {
    if let Some(p) = n {
        st.h_align = match p.attribute("hAlign") {
            Some("center") => 1,
            Some("right") => 2,
            _ => 0,
        };
        st.v_align = match p.attribute("vAlign") {
            Some("middle") => 1,
            Some("bottom") => 2,
            _ => 0,
        };
    }
    st
}

fn line_height(st: &TextStyle) -> f32 {
    st.size * 1.2
}

/// Margin insets `(left, top, right, bottom)` from a `<margin>` child.
fn margins(n: Node) -> (f32, f32, f32, f32) {
    match child(n, "margin") {
        Some(m) => (
            attr_measure(m, "leftInset").unwrap_or(0.0),
            attr_measure(m, "topInset").unwrap_or(0.0),
            attr_measure(m, "rightInset").unwrap_or(0.0),
            attr_measure(m, "bottomInset").unwrap_or(0.0),
        ),
        None => (0.0, 0.0, 0.0, 0.0),
    }
}

/// Edge stroke + fill from a `<border>`, `<rectangle>` or `<arc>` element.
fn edge_and_fill(n: Node) -> (Option<(Rgb, f32)>, Option<Rgb>) {
    if presence(n) != "visible" {
        return (None, None);
    }
    let stroke = match child(n, "edge") {
        Some(e) if presence(e) == "visible" && e.attribute("stroke") != Some("none") => {
            Some((parse_color(e).unwrap_or(BLACK), attr_measure(e, "thickness").unwrap_or(0.5)))
        }
        Some(_) => None,
        None => Some((BLACK, 0.5)),
    };
    let fill = child(n, "fill").filter(|f| presence(*f) == "visible").map(|f| parse_color(f).unwrap_or(Rgb(1.0, 1.0, 1.0)));
    (stroke, fill)
}

/// Border of a draw/field/subform: only drawn when it has an explicit edge.
fn border_items(n: Node, w: f32, h: f32) -> Option<Item> {
    let b = child(n, "border")?;
    if presence(b) != "visible" {
        return None;
    }
    let stroke = child(b, "edge")
        .filter(|e| presence(*e) == "visible" && e.attribute("stroke") != Some("none"))
        .map(|e| (parse_color(e).unwrap_or(BLACK), attr_measure(e, "thickness").unwrap_or(0.5)));
    let fill = child(b, "fill").and_then(parse_color);
    if stroke.is_none() && fill.is_none() {
        return None;
    }
    Some(Item { x: 0.0, y: 0.0, w, h, kind: Kind::Shape { fill, stroke, ellipse: false } })
}

fn text_item(text: &str, style: TextStyle, x: f32, y: f32, w: f32, h: f32) -> Item {
    let lines = wrap_text_lines(text, style.size, (w - 2.0).max(style.size));
    Item { x, y, w, h, kind: Kind::Text { lines, style } }
}

fn text_block_height(text: &str, style: &TextStyle, w: f32) -> f32 {
    let n = wrap_text_lines(text, style.size, (w - 2.0).max(style.size)).len().max(1);
    n as f32 * line_height(style) + 2.0
}

fn text_natural_width(text: &str, style: &TextStyle) -> f32 {
    text.lines().map(|l| helvetica_text_width(l, style.size)).fold(0.0, f32::max) + 4.0
}

#[derive(Debug, Clone)]
struct ExclCtx {
    name: String,
    value: Option<String>,
    index: usize,
}

struct PageGeometry {
    width: f32,
    height: f32,
    area: (f32, f32, f32, f32),
}

struct Converter<'b> {
    binder: &'b Binder,
    report: XfaConvertReport,
    unnamed_fields: usize,
}

impl<'b> Converter<'b> {
    /// Data contexts for each instance of a subform (handles `<occur>`).
    fn instances<'d>(&self, node: Node, ctx: &'d DataNode) -> Vec<&'d DataNode>
    where
        'b: 'd,
    {
        let name = node.attribute("name");
        let occur = child(node, "occur");
        let min = occur.and_then(|o| o.attribute("min")).and_then(|v| v.parse::<i64>().ok()).unwrap_or(1).max(0) as usize;
        let max = occur.and_then(|o| o.attribute("max")).and_then(|v| v.parse::<i64>().ok()).unwrap_or(min.max(1) as i64);
        let bind_none = child(node, "bind").and_then(|b| b.attribute("match")) == Some("none");
        let matches = match name {
            Some(n) if !bind_none => ctx.children_named(n),
            _ => Vec::new(),
        };
        let repeating = !(0..=1).contains(&max);
        if !repeating {
            return vec![matches.first().copied().unwrap_or(ctx)];
        }
        let mut out: Vec<&DataNode> = matches;
        if max >= 0 {
            out.truncate(max as usize);
        }
        while out.len() < min {
            out.push(ctx);
        }
        out
    }

    fn build_node(&mut self, node: Node, avail_w: f32, ctx: &DataNode, scope: &[String], excl: Option<&mut ExclCtx>) -> Vec<Block> {
        if presence(node) == "hidden" {
            return Vec::new();
        }
        let blocks = match node.tag_name().name() {
            "draw" => self.build_draw(node, avail_w).into_iter().collect(),
            "field" => vec![self.build_field(node, avail_w, ctx, scope, excl)],
            "subform" | "area" | "subformSet" => {
                let insts = self.instances(node, ctx);
                insts.into_iter().map(|c| self.build_container(node, avail_w, c, scope, None)).collect()
            }
            "exclGroup" => vec![self.build_container(node, avail_w, ctx, scope, None)],
            _ => Vec::new(),
        };
        if presence(node) == "invisible" {
            return blocks.into_iter().map(|b| Block { w: b.w, h: b.h, items: Vec::new() }).collect();
        }
        blocks
    }

    fn build_draw(&mut self, node: Node, avail_w: f32) -> Option<Block> {
        let style = parse_para(child(node, "para"), parse_font(child(node, "font"), TextStyle::default()));
        let (ml, mt, mr, mb) = margins(node);
        let explicit_w = attr_measure(node, "w");
        let explicit_h = attr_measure(node, "h");
        let val = value_elem(node);
        let mut items = Vec::new();
        let tag = val.map(|v| v.tag_name().name()).unwrap_or("");
        let (w, h) = match tag {
            "line" => {
                let v = val?;
                let w = explicit_w.unwrap_or(avail_w);
                let h = explicit_h.unwrap_or(0.0);
                let edge = child(v, "edge");
                let color = edge.and_then(parse_color).unwrap_or(BLACK);
                let width = edge.and_then(|e| attr_measure(e, "thickness")).unwrap_or(0.5);
                let (from, to) = if h <= 2.0 || h < w * 0.05 {
                    ((0.0, h / 2.0), (w, h / 2.0))
                } else if w <= 2.0 {
                    ((w / 2.0, 0.0), (w / 2.0, h))
                } else if v.attribute("slope") == Some("/") {
                    ((0.0, h), (w, 0.0))
                } else {
                    ((0.0, 0.0), (w, h))
                };
                items.push(Item { x: 0.0, y: 0.0, w, h, kind: Kind::Line { from, to, width, color } });
                (w, h)
            }
            "rectangle" | "arc" => {
                let v = val?;
                let w = explicit_w.unwrap_or(avail_w);
                let h = explicit_h.or_else(|| attr_measure(node, "minH")).unwrap_or(w.min(72.0));
                let (stroke, fill) = edge_and_fill(v);
                items.push(Item { x: 0.0, y: 0.0, w, h, kind: Kind::Shape { fill, stroke, ellipse: tag == "arc" } });
                (w, h)
            }
            "image" => {
                self.report.warnings.push(format!(
                    "Static image in draw '{}' is not supported and was skipped",
                    node.attribute("name").unwrap_or("?")
                ));
                let w = explicit_w.unwrap_or(avail_w);
                (w, explicit_h.unwrap_or(0.0))
            }
            _ => {
                let text = val.map(value_text).unwrap_or_default();
                let w = explicit_w.unwrap_or_else(|| (text_natural_width(&text, &style) + ml + mr).min(avail_w));
                let inner_w = (w - ml - mr).max(1.0);
                let h = explicit_h.unwrap_or_else(|| {
                    let hh = text_block_height(&text, &style, inner_w) + mt + mb;
                    hh.max(attr_measure(node, "minH").unwrap_or(0.0))
                });
                if !text.trim().is_empty() {
                    items.push(text_item(&text, style, ml, mt, inner_w, (h - mt - mb).max(1.0)));
                }
                (w, h)
            }
        };
        if let Some(b) = border_items(node, w, h) {
            items.insert(0, b);
        }
        if !items.is_empty() {
            self.report.static_elements_rendered += 1;
        }
        Some(Block { w, h, items })
    }

    fn build_field(&mut self, node: Node, avail_w: f32, ctx: &DataNode, scope: &[String], excl: Option<&mut ExclCtx>) -> Block {
        let font = parse_para(child(node, "para"), parse_font(child(node, "font"), TextStyle::default()));
        let ui = child(node, "ui").and_then(|u| elem_children(u).find(|c| c.tag_name().name() != "extras"));
        let ui_tag = ui.map(|u| u.tag_name().name()).unwrap_or("textEdit");
        let name = match node.attribute("name") {
            Some(n) => n.to_string(),
            None => {
                self.unnamed_fields += 1;
                format!("Field{}", self.unnamed_fields)
            }
        };

        // Caption
        let caption = child(node, "caption").filter(|c| presence(*c) == "visible");
        let cap_text = caption.and_then(value_elem).map(value_text).filter(|t| !t.trim().is_empty());
        let cap_style = caption
            .map(|c| parse_para(child(c, "para"), parse_font(child(c, "font"), font)))
            .unwrap_or(font);
        let placement = caption.and_then(|c| c.attribute("placement")).unwrap_or("left");
        let is_check = ui_tag == "checkButton";

        let w = attr_measure(node, "w").unwrap_or(avail_w).max(1.0);
        let multiline = ui.and_then(|u| u.attribute("multiLine")) == Some("1");
        let mut reserve = caption.and_then(|c| attr_measure(c, "reserve"));
        if cap_text.is_none() {
            reserve = Some(0.0);
        }
        let cap = cap_text.clone().unwrap_or_default();
        let vertical_caption = matches!(placement, "top" | "bottom");
        let reserve = reserve.unwrap_or_else(|| {
            if vertical_caption {
                text_block_height(&cap, &cap_style, w)
            } else {
                text_natural_width(&cap, &cap_style).min(w * 0.6)
            }
        });
        let default_box_h = if multiline { font.size * 4.0 } else { font.size * 1.8 + 2.0 };
        let h = attr_measure(node, "h").unwrap_or_else(|| {
            let base = if vertical_caption { reserve + default_box_h } else { default_box_h };
            base.max(attr_measure(node, "minH").unwrap_or(0.0))
        });

        // Caption & widget areas.
        let (cap_rect, mut wid) = match placement {
            "top" => ((0.0, 0.0, w, reserve), (0.0, reserve, w, (h - reserve).max(1.0))),
            "bottom" => ((0.0, h - reserve, w, reserve), (0.0, 0.0, w, (h - reserve).max(1.0))),
            "right" => ((w - reserve, 0.0, reserve, h), (0.0, 0.0, (w - reserve).max(1.0), h)),
            _ => ((0.0, 0.0, reserve, h), (reserve, 0.0, (w - reserve).max(1.0), h)),
        };
        if is_check {
            let size = ui.and_then(|u| attr_measure(u, "size")).unwrap_or(10.0).min(h).max(4.0);
            // With a right caption the box sits at the left edge.
            let cx = if placement == "right" { 0.0 } else { wid.0 };
            wid = (cx, (h - size) / 2.0, size, size);
        }
        let cap_rect = if is_check && placement == "right" {
            (wid.2 + 4.0, 0.0, (w - wid.2 - 4.0).max(1.0), h)
        } else {
            cap_rect
        };

        let mut items = Vec::new();
        if let Some(b) = border_items(node, w, h) {
            items.push(b);
        }
        if let Some(text) = &cap_text {
            let mut st = cap_style;
            if !vertical_caption {
                st.v_align = 1;
            }
            items.push(text_item(text, st, cap_rect.0, cap_rect.1, cap_rect.2, cap_rect.3));
            self.report.static_elements_rendered += 1;
        }

        // Value: datasets binding first, template default second.
        let bound = match &excl {
            Some(_) => None,
            None => self.binder.value_for(node, &name, ctx, scope),
        };
        let template_value = value_elem(node).map(value_text).filter(|t| !t.is_empty());
        if bound.as_deref().map(|v| !v.is_empty()).unwrap_or(false) {
            self.report.data_values_bound += 1;
        }
        let value = bound.filter(|v| !v.is_empty()).or(template_value);

        let item_texts = |n: Node| -> Vec<String> { elem_children(n).map(value_text).collect() };
        let items_elems: Vec<Node> = node.children().filter(|c| c.is_element() && c.tag_name().name() == "items").collect();
        let tooltip = child(node, "assist")
            .and_then(|a| child(a, "toolTip"))
            .and_then(|t| t.text())
            .map(str::to_string)
            .or_else(|| cap_text.clone());

        let mut spec = FieldSpec {
            name: name.clone(),
            kind: FormFieldKind::Text,
            value: None,
            options: Vec::new(),
            checked: false,
            export: None,
            multiline,
            font_size: font.size,
            tooltip,
        };
        let mut draw_box = true;
        match ui_tag {
            "checkButton" => {
                let on = items_elems.first().and_then(|i| item_texts(*i).into_iter().next()).unwrap_or_else(|| "1".into());
                draw_box = false;
                if let Some(ex) = excl {
                    ex.index += 1;
                    spec.kind = FormFieldKind::Radio;
                    spec.name = ex.name.clone();
                    let export: String = on.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
                    let export = if export.is_empty() { format!("Choice{}", ex.index) } else { export };
                    spec.checked = ex.value.as_deref() == Some(on.as_str());
                    spec.export = Some(export);
                } else {
                    spec.kind = FormFieldKind::Checkbox;
                    spec.checked = value.as_deref().map(|v| v.trim() == on.trim()).unwrap_or(false);
                    spec.export = Some("Yes".into());
                }
            }
            "choiceList" => {
                spec.kind = match ui.and_then(|u| u.attribute("open")) {
                    Some("multiSelect" | "always") => FormFieldKind::ListBox,
                    _ => FormFieldKind::Dropdown,
                };
                let display_el = items_elems.iter().find(|i| i.attribute("save") != Some("1")).or(items_elems.first());
                let save_el = items_elems.iter().find(|i| i.attribute("save") == Some("1"));
                let display = display_el.map(|i| item_texts(*i)).unwrap_or_default();
                let saved = save_el.map(|i| item_texts(*i)).unwrap_or_else(|| display.clone());
                spec.value = value.map(|v| match saved.iter().position(|s| *s == v) {
                    Some(i) => display.get(i).cloned().unwrap_or(v),
                    None => v,
                });
                spec.options = display;
            }
            "signature" => {
                spec.kind = FormFieldKind::Signature;
                draw_box = false;
            }
            "button" | "imageEdit" | "barcode" => {
                // No interactive equivalent: render as a static box.
                items.push(Item {
                    x: wid.0,
                    y: wid.1,
                    w: wid.2,
                    h: wid.3,
                    kind: Kind::Shape { fill: Some(Rgb(0.92, 0.92, 0.92)), stroke: Some((Rgb(0.5, 0.5, 0.5), 0.5)), ellipse: false },
                });
                self.report.warnings.push(format!("Field '{name}' ({ui_tag}) was rendered as a static box"));
                return Block { w, h, items };
            }
            _ => {
                spec.value = value;
            }
        }
        if draw_box {
            items.push(Item {
                x: wid.0,
                y: wid.1,
                w: wid.2,
                h: wid.3,
                kind: Kind::Shape { fill: None, stroke: Some((Rgb(0.55, 0.55, 0.6), 0.75)), ellipse: false },
            });
        }
        items.push(Item { x: wid.0, y: wid.1, w: wid.2, h: wid.3, kind: Kind::Field(Box::new(spec)) });
        Block { w, h, items }
    }

    fn build_container(&mut self, node: Node, avail_w: f32, ctx: &DataNode, scope: &[String], cols: Option<&[f32]>) -> Block {
        let layout = node.attribute("layout").unwrap_or("position");
        let (ml, mt, mr, mb) = margins(node);
        let w = attr_measure(node, "w").unwrap_or(avail_w).max(1.0);
        let inner_w = (w - ml - mr).max(1.0);
        let mut scope_v = scope.to_vec();
        if let Some(n) = node.attribute("name") {
            scope_v.push(n.to_string());
        }
        let mut excl = (node.tag_name().name() == "exclGroup").then(|| {
            let name = node.attribute("name").unwrap_or("RadioGroup").to_string();
            let value = self.binder.value_for(node, &name, ctx, scope).filter(|v| !v.is_empty());
            if value.is_some() {
                self.report.data_values_bound += 1;
            }
            ExclCtx { name, value, index: 0 }
        });
        let col_widths: Option<Vec<f32>> = node
            .attribute("columnWidths")
            .map(|s| s.split_whitespace().filter_map(parse_measure).collect());

        let mut items = Vec::new();
        let mut content_h: f32 = 0.0;
        let kids: Vec<Node> = elem_children(node).collect();
        match layout {
            "tb" | "table" => {
                let mut y = mt;
                for k in kids {
                    let child_cols = if layout == "table" { col_widths.as_deref() } else { None };
                    let blocks = if layout == "table" && k.tag_name().name() == "subform" {
                        self.instances(k, ctx)
                            .into_iter()
                            .map(|c| self.build_container(k, inner_w, c, &scope_v, child_cols))
                            .collect()
                    } else {
                        self.build_node(k, inner_w, ctx, &scope_v, excl.as_mut())
                    };
                    for b in blocks {
                        let bh = b.h;
                        items.extend(b.translated(ml, y));
                        y += bh;
                    }
                }
                content_h = y + mb;
            }
            "lr-tb" | "rl-tb" => {
                let (mut x, mut y, mut row_h) = (0.0_f32, mt, 0.0_f32);
                for k in kids {
                    for b in self.build_node(k, inner_w, ctx, &scope_v, excl.as_mut()) {
                        if x > 0.0 && x + b.w > inner_w + 0.01 {
                            y += row_h;
                            x = 0.0;
                            row_h = 0.0;
                        }
                        let bx = if layout == "rl-tb" { ml + inner_w - x - b.w } else { ml + x };
                        x += b.w;
                        row_h = row_h.max(b.h);
                        items.extend(b.translated(bx, y));
                    }
                }
                content_h = y + row_h + mb;
            }
            "row" => {
                let mut x = ml;
                let mut col = 0usize;
                let mut row_h: f32 = 0.0;
                for k in kids {
                    let span = k.attribute("colSpan").and_then(|s| s.parse::<i64>().ok()).unwrap_or(1);
                    let cw = cols.and_then(|c| {
                        let end = if span < 0 { c.len() } else { (col + span as usize).min(c.len()) };
                        (col < end).then(|| c[col..end].iter().sum::<f32>())
                    });
                    let child_avail = cw.unwrap_or_else(|| (ml + inner_w - x).max(1.0));
                    for mut b in self.build_node(k, child_avail, ctx, &scope_v, excl.as_mut()) {
                        if let Some(cw) = cw {
                            b.w = cw;
                        }
                        let bw = b.w;
                        row_h = row_h.max(b.h);
                        items.extend(b.translated(x, mt));
                        x += bw;
                    }
                    col += span.max(1) as usize;
                }
                content_h = mt + row_h + mb;
            }
            _ => {
                for k in kids {
                    let kx = attr_measure(k, "x").unwrap_or(0.0);
                    let ky = attr_measure(k, "y").unwrap_or(0.0);
                    let child_avail = attr_measure(k, "w").unwrap_or((inner_w - kx).max(1.0));
                    for b in self.build_node(k, child_avail, ctx, &scope_v, excl.as_mut()) {
                        let (dx, dy) = anchor_offset(k.attribute("anchorType"), b.w, b.h);
                        let (bx, by) = (ml + kx - dx, mt + ky - dy);
                        content_h = content_h.max(by + b.h + mb);
                        items.extend(b.translated(bx, by));
                    }
                }
            }
        }
        let h = attr_measure(node, "h").unwrap_or_else(|| content_h.max(attr_measure(node, "minH").unwrap_or(0.0)));
        if let Some(b) = border_items(node, w, h) {
            items.insert(0, b);
        }
        Block { w, h, items }
    }
}

fn anchor_offset(anchor: Option<&str>, w: f32, h: f32) -> (f32, f32) {
    let a = anchor.unwrap_or("topLeft");
    let dx = if a.ends_with("Center") { w / 2.0 } else if a.ends_with("Right") { w } else { 0.0 };
    let dy = if a.starts_with("middle") { h / 2.0 } else if a.starts_with("bottom") { h } else { 0.0 };
    (dx, dy)
}

// ---------------------------------------------------------------------------
// Pagination (flowed content with page breaks)
// ---------------------------------------------------------------------------

struct Flow {
    pages: Vec<Vec<Item>>,
    cursor: f32,
    area: (f32, f32, f32, f32),
}

impl Flow {
    fn top(&self) -> f32 {
        self.area.1
    }
    fn bottom(&self) -> f32 {
        self.area.1 + self.area.3
    }
    fn new_page(&mut self) {
        self.pages.push(Vec::new());
        self.cursor = self.top();
    }
    fn break_page(&mut self) {
        if self.cursor > self.top() + 0.01 {
            self.new_page();
        }
    }
    /// Place an atomic block at the cursor, breaking to a new page if it does
    /// not fit. Blocks taller than a page are sliced by item position.
    fn place(&mut self, block: Block, x: f32) {
        if self.cursor + block.h > self.bottom() + 0.01 {
            self.break_page();
        }
        let area_h = self.area.3.max(1.0);
        if block.h <= area_h + 0.01 {
            let y = self.cursor;
            self.cursor += block.h;
            let items = block.translated(x, y);
            self.pages.last_mut().expect("page").extend(items);
            return;
        }
        let start_page = self.pages.len() - 1;
        let base = self.cursor - self.top();
        for mut it in block.items {
            let rel = base + it.y;
            let p = start_page + (rel / area_h).floor().max(0.0) as usize;
            while self.pages.len() <= p {
                self.pages.push(Vec::new());
            }
            it.y = self.top() + rel - (p - start_page) as f32 * area_h;
            it.x += x;
            self.pages[p].push(it);
        }
        let total = base + block.h;
        while self.pages.len() <= start_page + (total / area_h).floor() as usize {
            self.pages.push(Vec::new());
        }
        self.cursor = self.top() + total - ((self.pages.len() - 1 - start_page) as f32) * area_h;
    }
}

fn has_break(n: Node, before: bool) -> bool {
    let (attr, tag) = if before { ("before", "breakBefore") } else { ("after", "breakAfter") };
    if let Some(b) = child(n, "break")
        && matches!(b.attribute(attr), Some("pageArea" | "pageEven" | "pageOdd" | "contentArea")) {
            return true;
        }
    child(n, tag)
        .map(|b| matches!(b.attribute("targetType"), Some("pageArea" | "contentArea")))
        .unwrap_or(false)
}

impl Converter<'_> {
    /// Flow the children of a breakable (`tb` / `table`) container across pages.
    fn flow_children(&mut self, flow: &mut Flow, node: Node, x: f32, avail_w: f32, ctx: &DataNode, scope: &[String]) {
        let (ml, mt, mr, mb) = margins(node);
        let x = x + ml;
        let avail_w = (avail_w - ml - mr).max(1.0);
        flow.cursor += mt;
        let mut scope_v = scope.to_vec();
        if let Some(n) = node.attribute("name") {
            scope_v.push(n.to_string());
        }
        let layout = node.attribute("layout").unwrap_or("position");
        let cols: Option<Vec<f32>> = node
            .attribute("columnWidths")
            .map(|s| s.split_whitespace().filter_map(parse_measure).collect());
        for k in elem_children(node) {
            let tag = k.tag_name().name();
            if presence(k) == "hidden" {
                continue;
            }
            if matches!(tag, "subform" | "subformSet") {
                for inst in self.instances(k, ctx) {
                    if has_break(k, true) {
                        flow.break_page();
                    }
                    let k_layout = k.attribute("layout");
                    let breakable = matches!(k_layout, Some("tb" | "table")) && k.attribute("h").is_none();
                    if breakable && presence(k) == "visible" {
                        self.flow_children(flow, k, x, attr_measure(k, "w").unwrap_or(avail_w).min(avail_w), inst, &scope_v);
                    } else {
                        let b = self.build_container(k, avail_w, inst, &scope_v, if layout == "table" { cols.as_deref() } else { None });
                        let b = if presence(k) == "invisible" { Block { items: Vec::new(), ..b } } else { b };
                        flow.place(b, x + attr_measure(k, "x").filter(|_| layout == "position").unwrap_or(0.0));
                    }
                    if has_break(k, false) {
                        flow.break_page();
                    }
                }
            } else {
                for b in self.build_node(k, avail_w, ctx, &scope_v, None) {
                    flow.place(b, x);
                }
            }
        }
        flow.cursor += mb;
    }
}

// ---------------------------------------------------------------------------
// Output
// ---------------------------------------------------------------------------

fn page_geometry<'a, 'i>(template: Node<'a, 'i>) -> (PageGeometry, Option<Node<'a, 'i>>) {
    let page_area = template.descendants().find(|n| n.is_element() && n.tag_name().name() == "pageArea");
    let (mut width, mut height) = (612.0_f32, 792.0_f32);
    if let Some(m) = page_area.and_then(|p| child(p, "medium")) {
        let short = attr_measure(m, "short").unwrap_or(612.0);
        let long = attr_measure(m, "long").unwrap_or(792.0);
        let (s, l) = (short.min(long), short.max(long));
        if m.attribute("orientation") == Some("landscape") {
            width = l;
            height = s;
        } else {
            width = s;
            height = l;
        }
    }
    let area = page_area
        .and_then(|p| child(p, "contentArea"))
        .map(|c| {
            let x = attr_measure(c, "x").unwrap_or(0.0);
            let y = attr_measure(c, "y").unwrap_or(0.0);
            let w = attr_measure(c, "w").unwrap_or(width - 2.0 * x);
            let h = attr_measure(c, "h").unwrap_or(height - 2.0 * y);
            (x, y, w, h)
        })
        .unwrap_or((36.0, 36.0, width - 72.0, height - 72.0));
    (PageGeometry { width, height, area }, page_area)
}

fn set_fill(c: &mut Content, rgb: Rgb) {
    c.set_fill_rgb(rgb.0, rgb.1, rgb.2);
}

fn set_stroke(c: &mut Content, rgb: Rgb) {
    c.set_stroke_rgb(rgb.0, rgb.1, rgb.2);
}

fn ellipse_path(c: &mut Content, x: f32, y: f32, w: f32, h: f32) {
    const K: f32 = 0.552_284_8;
    let (cx, cy, rx, ry) = (x + w / 2.0, y + h / 2.0, w / 2.0, h / 2.0);
    c.move_to(cx + rx, cy);
    c.cubic_to(cx + rx, cy + ry * K, cx + rx * K, cy + ry, cx, cy + ry);
    c.cubic_to(cx - rx * K, cy + ry, cx - rx, cy + ry * K, cx - rx, cy);
    c.cubic_to(cx - rx, cy - ry * K, cx - rx * K, cy - ry, cx, cy - ry);
    c.cubic_to(cx + rx * K, cy - ry, cx + rx, cy - ry * K, cx + rx, cy);
    c.close_path();
}

fn render_item(c: &mut Content, it: &Item, page_h: f32) {
    let pdf_y = |y: f32| page_h - y;
    match &it.kind {
        Kind::Text { lines, style } => {
            let lh = line_height(style);
            let total = lines.len() as f32 * lh;
            let top = match style.v_align {
                1 => it.y + ((it.h - total) / 2.0).max(0.0),
                2 => it.y + (it.h - total).max(0.0),
                _ => it.y + 1.0,
            };
            c.begin_text();
            c.set_font(Name(style.font.res_name()), style.size);
            set_fill(c, style.color);
            for (i, line) in lines.iter().enumerate() {
                let lw = helvetica_text_width(line, style.size);
                let x = match style.h_align {
                    1 => it.x + ((it.w - lw) / 2.0).max(0.0),
                    2 => it.x + (it.w - lw - 1.0).max(0.0),
                    _ => it.x + 1.0,
                };
                let baseline = top + i as f32 * lh + style.size * 0.9;
                c.set_text_matrix([1.0, 0.0, 0.0, 1.0, x, pdf_y(baseline)]);
                c.show(Str(&winansi_bytes(line)));
            }
            c.end_text();
        }
        Kind::Line { from, to, width, color } => {
            c.save_state();
            set_stroke(c, *color);
            c.set_line_width(*width);
            c.move_to(it.x + from.0, pdf_y(it.y + from.1));
            c.line_to(it.x + to.0, pdf_y(it.y + to.1));
            c.stroke();
            c.restore_state();
        }
        Kind::Shape { fill, stroke, ellipse } => {
            c.save_state();
            let (x, y, w, h) = (it.x, pdf_y(it.y + it.h), it.w, it.h);
            let path = |c: &mut Content| {
                if *ellipse {
                    ellipse_path(c, x, y, w, h);
                } else {
                    c.rect(x, y, w, h);
                }
            };
            if let Some(f) = fill {
                set_fill(c, *f);
                path(c);
                c.fill_nonzero();
            }
            if let Some((s, lw)) = stroke {
                set_stroke(c, *s);
                c.set_line_width(*lw);
                path(c);
                c.stroke();
            }
            c.restore_state();
        }
        Kind::Field(_) => {}
    }
}

fn write_pdf(pages: &[Vec<Item>], geo: &PageGeometry, title: Option<&str>) -> Vec<u8> {
    let mut pdf = Pdf::new();
    let catalog_id = Ref::new(1);
    let tree_id = Ref::new(2);
    let font_ids = [Ref::new(3), Ref::new(4), Ref::new(5), Ref::new(6)];
    let info_id = Ref::new(7);
    let mut next = 8;
    let mut page_refs = Vec::new();
    let mut content_refs = Vec::new();
    for _ in pages {
        page_refs.push(Ref::new(next));
        content_refs.push(Ref::new(next + 1));
        next += 2;
    }
    pdf.catalog(catalog_id).pages(tree_id);
    pdf.pages(tree_id).kids(page_refs.iter().copied()).count(pages.len() as i32);
    for (id, base) in font_ids.iter().zip([
        &b"Helvetica"[..],
        b"Helvetica-Bold",
        b"Helvetica-Oblique",
        b"Helvetica-BoldOblique",
    ]) {
        pdf.type1_font(*id).base_font(Name(base)).encoding_predefined(Name(b"WinAnsiEncoding"));
    }
    {
        let mut info = pdf.document_info(info_id);
        if let Some(t) = title {
            info.title(pdf_writer::TextStr(t));
        }
        info.producer(pdf_writer::TextStr("adobesucks XFA converter"));
    }
    for (i, items) in pages.iter().enumerate() {
        let mut page = pdf.page(page_refs[i]);
        page.parent(tree_id);
        page.media_box(Rect::new(0.0, 0.0, geo.width, geo.height));
        page.contents(content_refs[i]);
        {
            let mut res = page.resources();
            let mut fonts = res.fonts();
            for (fid, key) in font_ids.iter().zip([FontKey::Regular, FontKey::Bold, FontKey::Italic, FontKey::BoldItalic]) {
                fonts.pair(Name(key.res_name()), *fid);
            }
        }
        page.finish();
        let mut c = Content::new();
        for it in items {
            render_item(&mut c, it, geo.height);
        }
        pdf.stream(content_refs[i], &c.finish());
    }
    pdf.finish()
}

/// Convert an XFA form into a standard static PDF with interactive AcroForm
/// fields. The result contains no `/XFA` entry.
pub fn convert_xfa_to_standard_pdf(doc: &Document) -> PdfResult<(Vec<u8>, XfaConvertReport)> {
    if xfa_object(doc).is_none() {
        return Err(PdfError::Xfa("document does not contain an XFA form".into()));
    }
    let packets = xfa_packets(doc);
    let template_xml = packet_xml(&packets, "template").ok_or_else(|| PdfError::Xfa("XFA template packet not found".into()))?;
    let template_doc = parse_xml(&template_xml).ok_or_else(|| PdfError::Xfa("XFA template is not well-formed XML".into()))?;
    let template = template_doc.root_element();
    let template = if template.tag_name().name() == "template" {
        template
    } else {
        template
            .descendants()
            .find(|n| n.is_element() && n.tag_name().name() == "template")
            .ok_or_else(|| PdfError::Xfa("XFA template element not found".into()))?
    };
    let datasets_xml = packet_xml(&packets, "datasets");
    let binder = Binder::from_datasets(datasets_xml.as_deref());

    let root = child(template, "subform").ok_or_else(|| PdfError::Xfa("XFA template has no root subform".into()))?;
    let (geo, page_area) = page_geometry(template);

    let mut conv = Converter { binder: &binder, report: XfaConvertReport::default(), unnamed_fields: 0 };
    let mut flow = Flow { pages: vec![Vec::new()], cursor: geo.area.1, area: geo.area };
    let root_ctx = conv.instances(root, &binder.root).into_iter().next().unwrap_or(&binder.root);
    let root_layout = root.attribute("layout");
    if matches!(root_layout, Some("tb" | "table")) {
        conv.flow_children(&mut flow, root, geo.area.0, geo.area.2, root_ctx, &[]);
    } else {
        let b = conv.build_container(root, geo.area.2, root_ctx, &[], None);
        flow.place(b, geo.area.0);
    }
    while flow.pages.len() > 1 && flow.pages.last().map(Vec::is_empty).unwrap_or(false) {
        flow.pages.pop();
    }

    // Master-page (pageArea) static draws repeat on every page.
    if let Some(pa) = page_area {
        let mut overlay = Vec::new();
        for d in elem_children(pa).filter(|n| n.tag_name().name() == "draw") {
            if presence(d) != "visible" {
                continue;
            }
            let x = attr_measure(d, "x").unwrap_or(0.0);
            let y = attr_measure(d, "y").unwrap_or(0.0);
            if let Some(b) = conv.build_draw(d, attr_measure(d, "w").unwrap_or(geo.width - x)) {
                overlay.extend(b.translated(x, y));
            }
        }
        for p in &mut flow.pages {
            p.extend(overlay.iter().cloned());
        }
    }

    let title = doc
        .trailer
        .get(b"Info")
        .ok()
        .and_then(|i| as_dict_any(resolve(doc, i)))
        .and_then(|d| crate::pages::dict_get_text(doc, d, b"Title"));
    let base = write_pdf(&flow.pages, &geo, title.as_deref());
    let mut out = Document::load_mem(&base)?;

    // Interactive fields.
    let mut used: HashMap<String, usize> = HashMap::new();
    for (pi, items) in flow.pages.iter().enumerate() {
        for it in items {
            let Kind::Field(spec) = &it.kind else { continue };
            let name = if spec.kind == FormFieldKind::Radio {
                spec.name.clone()
            } else {
                let n = used.entry(spec.name.clone()).or_insert(0);
                *n += 1;
                if *n == 1 { spec.name.clone() } else { format!("{}_{}", spec.name, n) }
            };
            let info = FormFieldInfo {
                name,
                kind: spec.kind.clone(),
                page_index: pi,
                rect: PdfRect::new(it.x, geo.height - it.y - it.h, it.x + it.w, geo.height - it.y),
                value: spec.value.clone(),
                default_value: None,
                options: spec.options.clone(),
                export_value: spec.export.clone(),
                is_checked: spec.checked,
                is_readonly: false,
                is_required: false,
                is_multiline: spec.multiline,
                is_signed: false,
                flags: 0,
                tooltip: spec.tooltip.clone(),
                default_appearance: Some(format!("/Helv {} Tf 0 g", crate::pages::fmt_num(spec.font_size.clamp(4.0, 24.0)))),
                alignment: None,
            };
            match crate::forms::add_form_field(&mut out, &info) {
                Ok(()) => conv.report.form_fields_created += 1,
                Err(e) => conv.report.warnings.push(format!("Failed to create field '{}': {e}", info.name)),
            }
        }
    }
    crate::nuke::group_radio_fields(&mut out)?;

    let mut report = conv.report;
    report.pages_generated = flow.pages.len();
    let mut bytes = Vec::new();
    out.save_to(&mut bytes)?;
    Ok((bytes, report))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures;
    use lopdf::{dictionary, Stream, StringFormat};

    fn xfa_doc() -> Document {
        Document::load_mem(&fixtures::make_xfa_pdf().unwrap()).unwrap()
    }

    /// Build a minimal PDF whose `/XFA` is a single XDP stream.
    fn single_stream_xfa(template: &str, datasets: &str) -> Document {
        let xdp = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<xdp:xdp xmlns:xdp="http://ns.adobe.com/xdp/">{template}{datasets}</xdp:xdp>"#
        );
        let mut doc = crate::pages::test_util::make_doc(&["Please wait..."]);
        let sid = doc.add_object(Stream::new(dictionary! {}, xdp.into_bytes()));
        let acro = dictionary! { "Fields" => Object::Array(vec![]), "XFA" => Object::Reference(sid) };
        doc.catalog_mut().unwrap().set("AcroForm", Object::Dictionary(acro));
        doc
    }

    fn fields_of(bytes: &[u8]) -> Vec<FormFieldInfo> {
        crate::forms::extract_form_fields(&Document::load_mem(bytes).unwrap())
    }

    #[test]
    fn measure_units() {
        assert_eq!(parse_measure("1in"), Some(72.0));
        assert!((parse_measure("25.4mm").unwrap() - 72.0).abs() < 1e-3);
        assert!((parse_measure("2.54cm").unwrap() - 72.0).abs() < 1e-3);
        assert_eq!(parse_measure("12pt"), Some(12.0));
        assert_eq!(parse_measure("0.5"), Some(36.0));
        assert_eq!(parse_measure("abc"), None);
        assert_eq!(parse_measure_with("9.5", 1.0), Some(9.5));
    }

    #[test]
    fn inspects_fixture() {
        let info = inspect_xfa(&xfa_doc());
        assert!(info.is_xfa);
        assert!(info.is_dynamic_xfa);
        assert_eq!(info.packet_names, vec!["preamble", "config", "template", "datasets", "postamble"]);
        assert_eq!(info.field_count, 9);
    }

    #[test]
    fn non_xfa_document() {
        let doc = Document::load_mem(&fixtures::make_form_pdf().unwrap()).unwrap();
        let info = inspect_xfa(&doc);
        assert!(!info.is_xfa && info.packet_names.is_empty());
        assert!(matches!(convert_xfa_to_standard_pdf(&doc), Err(PdfError::Xfa(_))));
    }

    #[test]
    fn converts_fixture_with_bound_values() {
        let (bytes, report) = convert_xfa_to_standard_pdf(&xfa_doc()).unwrap();
        assert!(report.pages_generated >= 1);
        assert_eq!(report.form_fields_created, 9);
        assert!(report.static_elements_rendered >= 5);
        assert_eq!(report.data_values_bound, 8);

        let out = Document::load_mem(&bytes).unwrap();
        let cat = out.catalog().unwrap();
        let acro = dict_get_dict(&out, cat, b"AcroForm").unwrap();
        assert!(!acro.has(b"XFA"));
        assert!(inspect_xfa(&out).packet_names.is_empty());

        let fields = crate::forms::extract_form_fields(&out);
        let get = |n: &str| fields.iter().find(|f| f.name == n).unwrap_or_else(|| panic!("{n}"));
        assert_eq!(get("FullName").value.as_deref(), Some("Jordan Taylor"));
        assert_eq!(get("Email").value.as_deref(), Some("jordan.taylor@example.gov"));
        assert_eq!(get("ClearanceLevel").kind, FormFieldKind::Dropdown);
        assert_eq!(get("ClearanceLevel").value.as_deref(), Some("Secret"));
        assert_eq!(get("ClearanceLevel").options.len(), 4);
        assert!(get("SecurityBriefingComplete").is_checked);
        assert!(!get("NeedAdminAccess").is_checked);
        assert!(get("Justification").is_multiline);
        let sig = get("ApplicantSignature");
        assert_eq!(sig.kind, FormFieldKind::Signature);
        assert!(!sig.is_signed);

        // Positioned layout: FullName at x=0.5in (content area) + 0in, EmployeeId at +3.8in.
        let full = get("FullName");
        let emp = get("EmployeeId");
        assert!((emp.rect.x1 - full.rect.x1 - 3.8 * 72.0).abs() < 1.0);
        assert!((full.rect.y1 - emp.rect.y1).abs() < 0.01);
        // Flowed: checkboxes stacked top-to-bottom.
        assert!(get("SecurityBriefingComplete").rect.y1 > get("NeedAdminAccess").rect.y1);

        let text = crate::text::extract_page_text(&out, 0).unwrap();
        assert!(text.contains("PERSONNEL CLEARANCE"), "{text}");
        assert!(text.contains("SECTION 1"));
        assert!(!text.contains("Please wait"));
    }

    #[test]
    fn converted_output_renders() {
        let (bytes, _) = convert_xfa_to_standard_pdf(&xfa_doc()).unwrap();
        let page = crate::render::render_page_from_bytes(&bytes, 0, 0.5).unwrap();
        assert!(page.rgba.chunks(4).any(|p| p[0] < 100));
    }

    #[test]
    fn single_stream_xdp_and_page_breaks() {
        let mut fields = String::new();
        let mut data = String::new();
        for i in 0..40 {
            fields.push_str(&format!(
                r#"<field name="Line{i}" w="3in" h="0.4in"><ui><textEdit/></ui><caption placement="left" reserve="1in"><value><text>Item {i}</text></value></caption></field>"#
            ));
            data.push_str(&format!("<Line{i}>Value {i}</Line{i}>"));
        }
        let template = format!(
            r#"<template xmlns="http://www.xfa.org/schema/xfa-template/3.3/"><subform name="root" layout="tb"><pageSet><pageArea><medium short="210mm" long="297mm"/><contentArea x="10mm" y="10mm" w="190mm" h="277mm"/></pageArea></pageSet><subform name="List" layout="tb">{fields}</subform></subform></template>"#
        );
        let datasets = format!(
            r#"<xfa:datasets xmlns:xfa="http://www.xfa.org/schema/xfa-data/1.0/"><xfa:data><root><List>{data}</List></root></xfa:data></xfa:datasets>"#
        );
        let doc = single_stream_xfa(&template, &datasets);
        let info = inspect_xfa(&doc);
        assert_eq!(info.packet_names, vec!["template", "datasets"]);
        assert_eq!(info.field_count, 40);

        let (bytes, report) = convert_xfa_to_standard_pdf(&doc).unwrap();
        // 40 * 0.4in = 16in of content on 277mm (10.9in) areas → 2 pages.
        assert_eq!(report.pages_generated, 2);
        assert_eq!(report.data_values_bound, 40);
        let out = Document::load_mem(&bytes).unwrap();
        let infos = crate::pages::list_page_infos(&out);
        assert!((infos[0].width_pt - 595.28).abs() < 0.1);
        let fields = crate::forms::extract_form_fields(&out);
        assert_eq!(fields.len(), 40);
        let last = fields.iter().find(|f| f.name == "Line39").unwrap();
        assert_eq!(last.page_index, 1);
        assert_eq!(last.value.as_deref(), Some("Value 39"));
        // Caption reserve of 1in offsets the widget.
        assert!((last.rect.x1 - (10.0 * 72.0 / 25.4 + 72.0)).abs() < 0.5);
    }

    #[test]
    fn repeating_subforms_radio_groups_and_landscape() {
        let template = r#"<template><subform name="f" layout="tb">
            <pageSet><pageArea><medium short="8.5in" long="11in" orientation="landscape"/></pageArea></pageSet>
            <subform name="Row" layout="lr-tb" w="8in"><occur min="1" max="-1"/>
              <field name="Item" w="3in" h="0.3in"><ui><textEdit/></ui></field>
              <field name="Qty" w="1in" h="0.3in"><ui><numericEdit/></ui></field>
            </subform>
            <exclGroup name="Color" layout="tb">
              <field name="Red" w="2in" h="0.3in"><ui><checkButton shape="round"/></ui><caption placement="right"><value><text>Red</text></value></caption><items><text>R</text></items></field>
              <field name="Blue" w="2in" h="0.3in"><ui><checkButton shape="round"/></ui><caption placement="right"><value><text>Blue</text></value></caption><items><text>B</text></items></field>
            </exclGroup>
            <draw name="Box" w="2in" h="1in"><value><rectangle><edge thickness="2pt"/><fill><color value="255,0,0"/></fill></rectangle></value></draw>
            <draw name="Circle" w="1in" h="1in"><value><arc/></value></draw>
            <draw name="Hidden" presence="hidden"><value><text>SECRET HIDDEN</text></value></draw>
            <draw name="Rich" w="5in"><value><exData contentType="text/html"><body xmlns="http://www.w3.org/1999/xhtml"><p>Rich <b>bold</b> line</p><p>Second para</p></body></exData></value></draw>
          </subform></template>"#;
        let datasets = r#"<xfa:datasets xmlns:xfa="http://www.xfa.org/schema/xfa-data/1.0/"><xfa:data><f>
            <Row><Item>Apples</Item><Qty>3</Qty></Row>
            <Row><Item>Pears</Item><Qty>5</Qty></Row>
            <Row><Item>Plums</Item><Qty>7</Qty></Row>
            <Color>B</Color></f></xfa:data></xfa:datasets>"#;
        let doc = single_stream_xfa(template, datasets);
        let (bytes, report) = convert_xfa_to_standard_pdf(&doc).unwrap();
        let out = Document::load_mem(&bytes).unwrap();
        let info = &crate::pages::list_page_infos(&out)[0];
        assert_eq!((info.width_pt, info.height_pt), (792.0, 612.0));

        let fields = fields_of(&bytes);
        let items: Vec<_> = fields.iter().filter(|f| f.name.starts_with("Item")).collect();
        assert_eq!(items.len(), 3);
        assert_eq!(items[0].value.as_deref(), Some("Apples"));
        assert_eq!(items[2].value.as_deref(), Some("Plums"));
        assert!(fields.iter().any(|f| f.name == "Qty_3" && f.value.as_deref() == Some("7")));
        let radios: Vec<_> = fields.iter().filter(|f| f.kind == FormFieldKind::Radio).collect();
        assert_eq!(radios.len(), 2);
        assert!(radios.iter().all(|r| r.name == "Color"));
        assert!(!radios[0].is_checked && radios[1].is_checked);
        assert_eq!(report.data_values_bound, 7);

        let text = crate::text::extract_page_text(&out, 0).unwrap();
        assert!(!text.contains("SECRET HIDDEN"));
        assert!(text.contains("Second para"));
    }

    #[test]
    fn table_layout_uses_column_widths() {
        let template = r#"<template><subform name="f" layout="tb">
            <subform name="T" layout="table" columnWidths="1in 2in 3in">
              <subform name="R" layout="row">
                <draw w="0.5in"><value><text>A</text></value></draw>
                <field name="B"><ui><textEdit/></ui></field>
                <field name="C"><ui><textEdit/></ui></field>
              </subform>
            </subform></subform></template>"#;
        let doc = single_stream_xfa(template, "");
        let (bytes, _) = convert_xfa_to_standard_pdf(&doc).unwrap();
        let fields = fields_of(&bytes);
        let b = fields.iter().find(|f| f.name == "B").unwrap();
        let c = fields.iter().find(|f| f.name == "C").unwrap();
        assert!((b.rect.width() - 144.0).abs() < 0.5, "{:?}", b.rect);
        assert!((c.rect.x1 - b.rect.x2).abs() < 0.5);
        assert!((c.rect.width() - 216.0).abs() < 0.5);
    }

    #[test]
    fn explicit_break_and_bind_ref() {
        let template = r#"<template><subform name="f" layout="tb">
            <subform name="P1" layout="position" h="1in"><field name="A" w="2in" h="0.3in"><bind match="dataRef" ref="$record.Other.Deep"/></field></subform>
            <subform name="P2" layout="position" h="1in"><breakBefore targetType="pageArea"/><field name="Z" w="2in" h="0.3in"><bind match="none"/></field></subform>
          </subform></template>"#;
        let datasets = r#"<xfa:datasets xmlns:xfa="x"><xfa:data><f><Other><Deep>found</Deep></Other><Z>ignored</Z></f></xfa:data></xfa:datasets>"#;
        let doc = single_stream_xfa(template, datasets);
        let (bytes, report) = convert_xfa_to_standard_pdf(&doc).unwrap();
        assert_eq!(report.pages_generated, 2);
        let fields = fields_of(&bytes);
        let a = fields.iter().find(|f| f.name == "A").unwrap();
        assert_eq!(a.value.as_deref(), Some("found"));
        let z = fields.iter().find(|f| f.name == "Z").unwrap();
        assert_eq!(z.page_index, 1);
        assert_eq!(z.value, None);
    }

    #[test]
    fn missing_template_is_error() {
        let mut doc = crate::pages::test_util::make_doc(&["x"]);
        let sid = doc.add_object(Stream::new(dictionary! {}, b"<datasets/>".to_vec()));
        let acro = dictionary! {
            "XFA" => Object::Array(vec![Object::String(b"datasets".to_vec(), StringFormat::Literal), Object::Reference(sid)]),
        };
        doc.catalog_mut().unwrap().set("AcroForm", Object::Dictionary(acro));
        assert!(inspect_xfa(&doc).is_xfa);
        assert!(matches!(convert_xfa_to_standard_pdf(&doc), Err(PdfError::Xfa(_))));
    }
}
