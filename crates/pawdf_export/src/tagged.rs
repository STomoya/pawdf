//! A page of a tagged PDF: blocks from the structure tree (§14.7, §14.8).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use pawdf_layout::Layout;
use pawdf_layout::pdfminer::Params;
use pawdf_layout::table;
use pawdf_reader::{
    Diagnostic, MarkedContentRef, Page, PageContent, Path, Point, Rect, Segment, StructElement,
    StructKid, StructTree,
};

use crate::Error;
use crate::draft::{self, Draft, Item, Kind};
use crate::text::{clean, join_lines, marker, without_bullet};
use crate::tree::{Cell, Node, Table};

/// The structure tree, and which pages each element's content is on, so that reading a page does
/// not visit the whole tree.
pub(crate) struct Tree {
    pub tree: StructTree,
    /// The first and last page under each element, by its address. Elements without any are left
    /// out.
    pages: HashMap<*const StructElement, (usize, usize)>,
}

impl Tree {
    pub(crate) fn new(tree: StructTree) -> Self {
        let mut pages = HashMap::new();
        for e in &tree.roots {
            add_pages(e, &mut pages);
        }
        Tree { tree, pages }
    }

    fn is_on(&self, e: &Arc<StructElement>, page: usize) -> bool {
        let pages = self.pages.get(&Arc::as_ptr(e));
        pages.is_some_and(|(first, last)| (*first..=*last).contains(&page))
    }

    /// The children of `e`, without elements that have nothing on `page`.
    fn kids<'a>(
        &'a self,
        e: &'a StructElement,
        page: usize,
    ) -> impl Iterator<Item = &'a StructKid> {
        e.children.iter().filter(move |k| match k {
            StructKid::Element(e) => self.is_on(e, page),
            _ => true,
        })
    }
}

fn add_pages(
    e: &Arc<StructElement>,
    out: &mut HashMap<*const StructElement, (usize, usize)>,
) -> Option<(usize, usize)> {
    let mut pages: Option<(usize, usize)> = None;
    for k in &e.children {
        let of = match k {
            StructKid::Element(e) => add_pages(e, out),
            StructKid::MarkedContent(m) => m.page.map(|p| (p, p)),
            StructKid::Object(_) => None,
        };
        pages = match (pages, of) {
            (Some((a, b)), Some((c, d))) => Some((a.min(c), b.max(d))),
            (a, b) => a.or(b),
        };
    }
    // An element without content can still have a page, for its `/ActualText`.
    let pages = pages.or(e.page.map(|p| (p, p)))?;
    out.insert(Arc::as_ptr(e), pages);
    Some(pages)
}

/// `None`, with `content` untouched, when no element points at content on this page.
pub(crate) fn draft(
    content: &mut PageContent,
    tree: &Tree,
    page: &Page,
    params: &Params,
) -> Result<Option<Draft>, Error> {
    let mut keys = HashSet::new();
    let roots = || {
        let roots = tree.tree.roots.iter();
        roots.filter(|e| tree.is_on(e, page.index()))
    };
    for e in roots() {
        references(tree, e, page.index(), &mut keys);
    }
    let mut sequences: HashMap<Key, Vec<usize>> = HashMap::new();
    let mut owner = vec![None; content.glyphs.len()];
    let mut any = false;
    for (i, m) in content.marked_contents.iter().enumerate() {
        let key = m.mcid.map(|mcid| (m.stream.map(|r| r.num), mcid));
        let Some(key) = key.filter(|k| keys.contains(k)) else {
            continue;
        };
        sequences.entry(key).or_default().push(i);
        any |= !(m.glyphs.is_empty() && m.paths.is_empty() && m.images.is_empty());
        // A parent precedes its children, so the innermost sequence is written last.
        if let Some(glyphs) = owner.get_mut(m.glyphs.clone()) {
            glyphs.fill(Some(i));
        }
    }
    if !any {
        return Ok(None);
    }
    let diagnostics = std::mem::take(&mut content.diagnostics);
    draft::apply_actual_text(content);
    for i in 0..content.marked_contents.len() {
        if content.marked_contents[i].tag == "Artifact" {
            hide(content, i);
        }
    }
    let mut walk = Walk {
        tree,
        page,
        params,
        sequences,
        owner,
        used: vec![false; content.marked_contents.len()],
        consumed: vec![false; content.glyphs.len()],
        pictured: vec![false; content.images.len()],
        content,
        replaced: false,
        sets: Vec::new(),
        diagnostics,
    };
    let mut flow = Flow::default();
    for e in roots() {
        walk.element(e, &mut flow, 0)?;
    }
    walk.close(&mut flow);
    walk.finish(flow.blocks).map(Some)
}

/// The object number of the content stream, `None` for the page's own, and the MCID.
/// Generations are ignored, as `File::resolve` does.
type Key = (Option<u32>, u32);

fn key(m: &MarkedContentRef) -> Key {
    (m.stream.map(|r| r.num), m.mcid)
}

/// The marked content of `page` under `e`. Recursion is bounded by the reader's depth limit, as
/// for every walk here.
fn references(tree: &Tree, e: &StructElement, page: usize, out: &mut HashSet<Key>) {
    for k in tree.kids(e, page) {
        match k {
            StructKid::Element(e) => references(tree, e, page, out),
            StructKid::MarkedContent(m) if m.page == Some(page) => {
                out.insert(key(m));
            }
            _ => {}
        }
    }
}

fn first_page(e: &StructElement) -> Option<usize> {
    e.children.iter().find_map(|k| match k {
        StructKid::Element(e) => first_page(e),
        StructKid::MarkedContent(m) => m.page,
        StructKid::Object(_) => None,
    })
}

/// Hides the content of sequence `i`.
fn hide(content: &mut PageContent, i: usize) {
    let m = &content.marked_contents[i];
    for g in content
        .glyphs
        .get_mut(m.glyphs.clone())
        .into_iter()
        .flatten()
    {
        g.hidden = true;
    }
    for p in content.paths.get_mut(m.paths.clone()).into_iter().flatten() {
        p.hidden = true;
    }
    for m in content
        .images
        .get_mut(m.images.clone())
        .into_iter()
        .flatten()
    {
        m.hidden = true;
    }
}

fn elements(e: &StructElement) -> impl Iterator<Item = &Arc<StructElement>> {
    e.children.iter().filter_map(|k| match k {
        StructKid::Element(e) => Some(e),
        _ => None,
    })
}

/// The outermost elements under `e` for which `f` holds, in tree order.
fn find<'a>(
    e: &'a StructElement,
    f: &impl Fn(&str) -> bool,
    out: &mut Vec<&'a Arc<StructElement>>,
) {
    for k in elements(e) {
        match f(&k.standard) {
            true => out.push(k),
            false => find(k, f, out),
        }
    }
}

/// Elements that continue the text around them (§14.8.4.7), and wrappers without meaning.
fn is_inline(role: &str) -> bool {
    matches!(
        role,
        "Span"
            | "Quote"
            | "Reference"
            | "BibEntry"
            | "Code"
            | "Link"
            | "Annot"
            | "Em"
            | "Strong"
            | "Sub"
            | "Ruby"
            | "RB"
            | "RT"
            | "RP"
            | "Warichu"
            | "WT"
            | "WP"
            | "Formula"
            | "Lbl"
            | "LBody"
            | "NonStruct"
            | "Private"
    )
}

fn heading_level(role: &str, sects: usize) -> Option<u8> {
    let level = match role {
        "Title" => 1,
        "H" => sects,
        _ => role.strip_prefix('H')?.parse().ok()?,
    };
    Some(level.clamp(1, 6) as u8)
}

/// Kept out of a figure's content: text of its own.
fn stands_alone(role: &str) -> bool {
    matches!(role, "Caption" | "Table")
}

/// Text still being collected.
enum Piece {
    Glyphs(Vec<usize>),
    Text(String),
}

/// Collected text: glyphs as an index into [`Walk::sets`].
enum Part {
    Set(usize),
    Text(String),
}

enum Block {
    Text {
        level: Option<u8>,
        parts: Vec<Part>,
    },
    List {
        ordered: bool,
        items: Vec<Vec<Block>>,
    },
    Node {
        node: Node,
        bbox: Rect,
    },
}

/// The blocks made so far, and the one still open.
#[derive(Default)]
struct Flow {
    blocks: Vec<Block>,
    run: Vec<Piece>,
    /// Figures met inside the open block, written after it.
    held: Vec<Block>,
    /// Of the heading the open block is in.
    level: Option<u8>,
}

struct Walk<'a> {
    tree: &'a Tree,
    content: &'a mut PageContent,
    page: &'a Page,
    params: &'a Params,
    /// Indices into the page's marked contents.
    sequences: HashMap<Key, Vec<usize>>,
    /// The innermost referenced sequence of each glyph.
    owner: Vec<Option<usize>>,
    /// Sequences already read, so that a second reference repeats nothing.
    used: Vec<bool>,
    /// Glyphs already placed in a block.
    consumed: Vec<bool>,
    /// Images already shown by a figure.
    pictured: Vec<bool>,
    /// Inside an element whose `/ActualText` replaced its content.
    replaced: bool,
    sets: Vec<Vec<usize>>,
    diagnostics: Vec<Diagnostic>,
}

impl Walk<'_> {
    fn element(
        &mut self,
        e: &Arc<StructElement>,
        flow: &mut Flow,
        sects: usize,
    ) -> Result<(), Error> {
        let role = e.standard.as_str();
        match role {
            "Artifact" => {
                for i in self.under(e, &|_| false) {
                    hide(self.content, i);
                }
                return Ok(());
            }
            "Figure" => return self.figure(e, flow, sects),
            _ => {}
        }
        let inline = is_inline(role);
        let level = heading_level(role, sects);
        let outer = flow.level;
        if !inline {
            self.close(flow);
            flow.level = level.or(outer);
        }
        let replaced = self.replaced;
        self.replace(e, flow);
        match role {
            "Table" => self.table(e, flow, sects)?,
            "L" => self.list(e, flow, sects)?,
            _ => self.kids(e, flow, sects + usize::from(role == "Sect"))?,
        }
        self.replaced = replaced;
        if !inline {
            self.close(flow);
            flow.level = outer;
        }
        Ok(())
    }

    fn kids(&mut self, e: &StructElement, flow: &mut Flow, sects: usize) -> Result<(), Error> {
        for k in self.tree.kids(e, self.page.index()) {
            match k {
                StructKid::Element(e) => self.element(e, flow, sects)?,
                StructKid::MarkedContent(m) => self.read(m, flow),
                StructKid::Object(_) => {}
            }
        }
        Ok(())
    }

    /// Adds the sequence's glyphs to the open block.
    fn read(&mut self, m: &MarkedContentRef, flow: &mut Flow) {
        for i in self.at(m).to_vec() {
            if std::mem::replace(&mut self.used[i], true) {
                continue;
            }
            let glyphs: Vec<usize> = self.owned(i).filter(|g| !self.consumed[*g]).collect();
            for &g in &glyphs {
                self.consumed[g] = true;
            }
            match flow.run.last_mut() {
                Some(Piece::Glyphs(run)) => run.extend(glyphs),
                _ => flow.run.push(Piece::Glyphs(glyphs)),
            }
        }
    }

    fn at(&self, m: &MarkedContentRef) -> &[usize] {
        let here = m.page == Some(self.page.index());
        let found = self.sequences.get(&key(m)).filter(|_| here);
        found.map_or(&[], Vec::as_slice)
    }

    fn owned(&self, i: usize) -> impl Iterator<Item = usize> + '_ {
        let glyphs = self.content.marked_contents[i].glyphs.clone();
        glyphs.filter(move |g| self.owner.get(*g) == Some(&Some(i)))
    }

    /// The sequences under `e` on this page, leaving out elements whose role `skip` accepts.
    fn under(&self, e: &StructElement, skip: &impl Fn(&str) -> bool) -> Vec<usize> {
        let mut out = Vec::new();
        self.collect(e, skip, &mut out);
        out
    }

    fn collect(&self, e: &StructElement, skip: &impl Fn(&str) -> bool, out: &mut Vec<usize>) {
        for k in &e.children {
            match k {
                StructKid::Element(e) if !skip(&e.standard) => self.collect(e, skip, out),
                StructKid::MarkedContent(m) => out.extend_from_slice(self.at(m)),
                _ => {}
            }
        }
    }

    /// Applies the element's `/ActualText` (§14.9.4), unless an outer one replaced it already.
    /// Content on several pages is replaced on the first one and dropped on the others.
    fn replace(&mut self, e: &StructElement, flow: &mut Flow) {
        let Some(text) = e.actual_text.as_ref().filter(|_| !self.replaced) else {
            return;
        };
        self.replaced = true;
        let first = first_page(e).or(e.page) == Some(self.page.index());
        let text = if first { text.as_str() } else { "" };
        let mut glyphs: Vec<usize> = self
            .under(e, &|_| false)
            .into_iter()
            .flat_map(|i| self.owned(i))
            .filter(|g| !self.consumed[*g])
            .collect();
        glyphs.sort_unstable();
        glyphs.dedup();
        if glyphs.is_empty() {
            flow.run.push(Piece::Text(text.to_owned()));
        }
        draft::replace_text(&mut self.content.glyphs, glyphs, text);
    }

    /// Ends the open block.
    fn close(&mut self, flow: &mut Flow) {
        let mut parts = Vec::new();
        for piece in flow.run.drain(..) {
            parts.push(match piece {
                Piece::Glyphs(glyphs) => {
                    self.sets.push(glyphs);
                    Part::Set(self.sets.len() - 1)
                }
                Piece::Text(text) => Part::Text(text),
            });
        }
        if !parts.is_empty() {
            let level = flow.level;
            flow.blocks.push(Block::Text { level, parts });
        }
        flow.blocks.append(&mut flow.held);
    }

    fn figure(&mut self, e: &StructElement, flow: &mut Flow, sects: usize) -> Result<(), Error> {
        let mut bbox: Option<Rect> = None;
        let mut index = None;
        for i in self.under(e, &stands_alone) {
            self.used[i] = true;
            for g in self.owned(i).collect::<Vec<_>>() {
                self.consumed[g] = true;
            }
            let m = &self.content.marked_contents[i];
            let glyphs = self
                .content
                .glyphs
                .get(m.glyphs.clone())
                .into_iter()
                .flatten();
            let paths = self
                .content
                .paths
                .get(m.paths.clone())
                .into_iter()
                .flatten();
            let boxes = glyphs
                .filter(|g| !g.hidden)
                .filter_map(|g| draft::visible(g.bbox, g.clip, self.page))
                .chain(
                    paths
                        .filter(|p| !p.hidden)
                        .filter_map(|p| draft::visible(path_box(p)?, p.clip, self.page)),
                );
            bbox = boxes.chain(bbox).reduce(draft::union);
            for i in m.images.clone() {
                if let Some(b) = draft::image_box(self.content, i, self.page) {
                    index.get_or_insert(i);
                    bbox = Some(bbox.map_or(b, |a| draft::union(a, b)));
                }
                if let Some(p) = self.pictured.get_mut(i) {
                    *p = true;
                }
            }
        }
        if let Some(bbox) = bbox {
            let alt = e.alt.as_deref().or(e.actual_text.as_deref()).map(clean);
            let node = Node::Image { index, bbox, alt };
            let image = Block::Node { node, bbox };
            match flow.run.is_empty() {
                true => flow.blocks.push(image),
                false => flow.held.push(image),
            }
        }
        let mut kept = Vec::new();
        find(e, &stands_alone, &mut kept);
        for k in kept {
            self.element(k, flow, sects)?;
        }
        Ok(())
    }

    fn list(&mut self, e: &StructElement, flow: &mut Flow, sects: usize) -> Result<(), Error> {
        let mut items: Vec<Vec<Block>> = Vec::new();
        let mut ordered = None;
        for k in self.tree.kids(e, self.page.index()) {
            let k = match k {
                StructKid::Element(k) => k,
                StructKid::MarkedContent(m) => {
                    self.read(m, flow);
                    continue;
                }
                StructKid::Object(_) => continue,
            };
            let mut item = Flow::default();
            match k.standard.as_str() {
                "LI" => {
                    self.item(k, &mut item, &mut ordered, sects)?;
                    self.close(&mut item);
                    items.push(item.blocks);
                }
                "L" => {
                    self.element(k, &mut item, sects)?;
                    match items.last_mut() {
                        Some(last) => last.append(&mut item.blocks),
                        None => items.push(item.blocks),
                    }
                }
                _ => self.element(k, flow, sects)?,
            }
        }
        self.close(flow);
        flow.blocks.push(Block::List {
            ordered: ordered.unwrap_or(false),
            items,
        });
        Ok(())
    }

    /// Reads a list item, dropping a label that is only a marker. `ordered` takes the kind of the
    /// list's first label.
    fn item(
        &mut self,
        e: &StructElement,
        flow: &mut Flow,
        ordered: &mut Option<bool>,
        sects: usize,
    ) -> Result<(), Error> {
        let replaced = self.replaced;
        self.replace(e, flow);
        for k in self.tree.kids(e, self.page.index()) {
            match k {
                StructKid::Element(k) if k.standard == "Lbl" => {
                    let mut label = Flow::default();
                    self.element(k, &mut label, sects)?;
                    let mut text = String::new();
                    for piece in &label.run {
                        match piece {
                            Piece::Glyphs(glyphs) => {
                                let glyphs = glyphs.iter().map(|g| &self.content.glyphs[*g]);
                                text.extend(glyphs.filter(|g| !g.hidden).map(|g| g.text.as_str()));
                            }
                            Piece::Text(t) => text.push_str(t),
                        }
                    }
                    let kind = marker(&text);
                    ordered.get_or_insert(kind.unwrap_or(false));
                    if kind.is_none() {
                        flow.run.append(&mut label.run);
                    }
                    flow.blocks.append(&mut label.blocks);
                    flow.held.append(&mut label.held);
                }
                StructKid::Element(k) => self.element(k, flow, sects)?,
                StructKid::MarkedContent(m) => self.read(m, flow),
                StructKid::Object(_) => {}
            }
        }
        self.replaced = replaced;
        Ok(())
    }

    fn table(
        &mut self,
        e: &Arc<StructElement>,
        flow: &mut Flow,
        sects: usize,
    ) -> Result<(), Error> {
        let under = self.under(e, &|role| role == "Caption");
        if !under
            .iter()
            .any(|i| !self.content.marked_contents[*i].glyphs.is_empty())
        {
            return self.kids(e, flow, sects);
        }
        self.replace_cells(e);
        let Some(found) = self.tagged_table(e)? else {
            return self.kids(e, flow, sects);
        };
        let mut captions = Vec::new();
        find(e, &|role| role == "Caption", &mut captions);
        for c in captions {
            self.element(c, flow, sects)?;
        }
        self.close(flow);
        let bbox = found.bbox;
        let table = self.cells(found)?;
        if table.cells.iter().any(|c| !c.text.is_empty()) {
            let node = Node::Table(table);
            flow.blocks.push(Block::Node { node, bbox });
        }
        let mut figures = Vec::new();
        find(e, &|role| role == "Figure", &mut figures);
        for f in figures {
            self.figure(f, flow, sects)?;
        }
        Ok(())
    }

    /// Applies `/ActualText` inside a table, whose cells are read as a whole.
    fn replace_cells(&mut self, e: &StructElement) {
        for k in elements(e).filter(|k| k.standard != "Caption") {
            let replaced = self.replaced;
            self.replace(k, &mut Flow::default());
            self.replace_cells(k);
            self.replaced = replaced;
        }
    }

    /// The table as layout reads it, without glyphs already placed elsewhere.
    fn tagged_table(&mut self, e: &Arc<StructElement>) -> Result<Option<table::Table>, Error> {
        let glyphs = self.content.glyphs.iter_mut().enumerate();
        let placed: Vec<usize> = glyphs
            .filter(|(i, g)| self.consumed[*i] && !g.hidden)
            .map(|(i, g)| {
                g.hidden = true;
                i
            })
            .collect();
        let tree = StructTree {
            roots: vec![Arc::clone(e)],
            diagnostics: Vec::new(),
        };
        let found = table::tagged(
            self.content,
            &tree,
            self.page.index(),
            self.page.media_box(),
            self.page.rotate(),
            &self.page.display_matrix(),
            None,
            self.params,
        )?;
        for i in placed {
            self.content.glyphs[i].hidden = false;
        }
        draft::add_diagnostics(&mut self.diagnostics, found.diagnostics);
        // Tables nested in its cells follow it, and are in its text already.
        Ok(found.tables.into_iter().next())
    }

    /// Marks the table's glyphs as placed, and numbers its rows from the first one here.
    fn cells(&mut self, t: table::Table) -> Result<Table, Error> {
        let layouts: Vec<_> = t.cells.iter().map(|c| &c.layout).collect();
        let (page, params) = (self.page, self.params);
        let texts = draft::cell_texts(&layouts, self.content, page, params, &mut self.diagnostics)?;
        let mut rows: Vec<usize> = t.cells.iter().map(|c| c.row).collect();
        rows.dedup();
        let at = |row: usize| rows.partition_point(|r| *r < row);
        let mut cells = Vec::with_capacity(t.cells.len());
        for (c, text) in t.cells.into_iter().zip(texts) {
            for g in draft::layout_glyphs(&c.layout) {
                self.consumed[g] = true;
            }
            let row = at(c.row);
            cells.push(Cell {
                row,
                col: c.col,
                row_span: at(c.row.saturating_add(c.row_span)) - row,
                col_span: c.col_span,
                header: c.header,
                text,
            });
            draft::add_diagnostics(&mut self.diagnostics, c.layout.diagnostics);
        }
        Ok(Table {
            rows: rows.len(),
            cols: t.cols,
            cells,
        })
    }

    /// Groups the collected glyphs, and adds what no element reached.
    fn finish(mut self, blocks: Vec<Block>) -> Result<Draft, Error> {
        let page = self.page;
        let diagnostics = &mut self.diagnostics;
        let layouts = draft::group(self.content, page, self.params, &self.sets, diagnostics)?;
        let mut items: Vec<Item> = blocks
            .into_iter()
            .filter_map(|b| self.fill(b, &layouts))
            .map(|(node, bbox)| Item {
                bbox,
                kind: Kind::Node(node),
            })
            .collect();
        for (g, consumed) in self.content.glyphs.iter_mut().zip(&self.consumed) {
            g.hidden |= consumed;
        }
        let rest = draft::text_items(self.content, page, self.params, &mut self.diagnostics)?;
        let mut new: Vec<Item> = rest
            .into_iter()
            .map(|i| match i.kind {
                Kind::Text { text, .. } => Item {
                    kind: Kind::Node(Node::Paragraph { text }),
                    ..i
                },
                Kind::Node(_) => i,
            })
            .collect();
        new.extend(draft::loose_images(self.content, page, &self.pictured));
        draft::insert(&mut items, new);
        Ok(Draft {
            items,
            height: draft::height(page),
            tagged: true,
            sizes: Default::default(),
            diagnostics: self.diagnostics,
        })
    }

    /// The finished node and its box; `None` when it has no content.
    fn fill(&self, block: Block, layouts: &[Vec<Layout>]) -> Option<(Node, Option<Rect>)> {
        match block {
            Block::Text { level, parts } => {
                let mut lines: Vec<&str> = Vec::new();
                let mut bbox = None;
                for part in &parts {
                    match part {
                        Part::Set(i) => {
                            let blocks = layouts
                                .get(*i)
                                .into_iter()
                                .flatten()
                                .flat_map(|l| &l.blocks);
                            lines.extend(blocks.flat_map(|b| &b.lines).map(|l| l.text.as_str()));
                            let set = self.sets[*i].iter().copied();
                            let display = self.page.display_matrix();
                            let here = draft::glyphs_box(self.content, &display, set);
                            bbox = here.into_iter().chain(bbox).reduce(draft::union);
                        }
                        Part::Text(text) => lines.push(text),
                    }
                }
                let text = join_lines(lines);
                if text.is_empty() {
                    return None;
                }
                let node = match level {
                    Some(level) => Node::Heading { level, text },
                    None => Node::Paragraph { text },
                };
                Some((node, bbox))
            }
            Block::List { ordered, items } => {
                let mut bbox = None;
                let mut filled = Vec::new();
                for item in items {
                    let mut nodes = Vec::new();
                    for (node, here) in item.into_iter().filter_map(|b| self.fill(b, layouts)) {
                        nodes.push(match node {
                            Node::Paragraph { text } if nodes.is_empty() => Node::Paragraph {
                                text: without_bullet(&text).to_owned(),
                            },
                            _ => node,
                        });
                        bbox = here.into_iter().chain(bbox).reduce(draft::union);
                    }
                    if !nodes.is_empty() {
                        filled.push(nodes);
                    }
                }
                let items = filled;
                (!items.is_empty()).then_some((Node::List { ordered, items }, bbox))
            }
            Block::Node { node, bbox } => Some((node, Some(bbox))),
        }
    }
}

/// The bound of the path's points, control points included, in user space.
fn path_box(p: &Path) -> Option<Rect> {
    let at = |p: &Point| Rect {
        x0: p.x,
        y0: p.y,
        x1: p.x,
        y1: p.y,
    };
    let bound = |s: &Segment| match s {
        Segment::MoveTo(a) | Segment::LineTo(a) => Some(at(a)),
        Segment::CurveTo(a, b, c) => Some(draft::union(draft::union(at(a), at(b)), at(c))),
        Segment::Close => None,
    };
    p.segments.iter().filter_map(bound).reduce(draft::union)
}
