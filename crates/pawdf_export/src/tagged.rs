//! A page of a tagged PDF: blocks from the structure tree (§14.7, §14.8).

use std::collections::{BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use pawdf_layout::pdfminer::Params;
use pawdf_layout::table::{self, Slot};
use pawdf_layout::{Layout, Line};
use pawdf_reader::{
    Diagnostic, MarkedContentRef, Page, PageContent, Path, Point, Rect, Segment, StructElement,
    StructKid, StructTree,
};

use crate::Error;
use crate::cut::Ends;
use crate::draft::{self, Draft, Item, Kind};
use crate::text::{clean, first_number, is_bullet, join_lines, repeated_bullet, without_bullet};
use crate::tree::{Cell, Node, Table};

/// The structure tree, with what is needed to read a page without visiting all of it. Elements are
/// known by their address.
pub(crate) struct Tree {
    pub tree: StructTree,
    /// The children of an element with content on a page, by index; of the root under a null
    /// address.
    kids: HashMap<(*const StructElement, usize), Vec<usize>>,
    /// Each table row's index, and the places of its cells.
    rows: HashMap<*const StructElement, (usize, Vec<Slot>)>,
}

impl Tree {
    pub(crate) fn new(tree: StructTree) -> Self {
        let (mut kids, mut rows) = (HashMap::new(), HashMap::new());
        for (i, e) in tree.roots.iter().enumerate() {
            for page in add_kids(e, &mut kids) {
                let on_page = kids.entry((std::ptr::null(), page)).or_default();
                on_page.push(i);
            }
            add_rows(e, &mut rows);
        }
        Tree { tree, kids, rows }
    }

    fn roots(&self, page: usize) -> impl Iterator<Item = &StructElement> {
        let on_page = self.kids.get(&(std::ptr::null(), page));
        let roots = on_page.into_iter().flatten();
        roots.filter_map(|i| Some(self.tree.roots.get(*i)?.as_ref()))
    }

    /// The children of `e` with content on `page`.
    fn kids<'a>(
        &'a self,
        e: &'a StructElement,
        page: usize,
    ) -> impl Iterator<Item = &'a StructKid> {
        let on_page = self.kids.get(&(std::ptr::from_ref(e), page));
        on_page
            .into_iter()
            .flatten()
            .filter_map(|i| e.children.get(*i))
    }
}

/// Records the children of `e` and of the elements under it by page. Returns the pages it has
/// content on. Recursion is bounded by the reader's depth limit, as for every walk here.
fn add_kids(
    e: &StructElement,
    out: &mut HashMap<(*const StructElement, usize), Vec<usize>>,
) -> BTreeSet<usize> {
    let mut pages = BTreeSet::new();
    for (i, k) in e.children.iter().enumerate() {
        let on = match k {
            StructKid::Element(e) => add_kids(e, out),
            StructKid::MarkedContent(m) => m.page.into_iter().collect(),
            StructKid::Object(_) => BTreeSet::new(),
        };
        for page in on {
            out.entry((e, page)).or_default().push(i);
            pages.insert(page);
        }
    }
    if pages.is_empty() && e.actual_text.is_some() {
        pages.extend(e.page);
    }
    pages
}

fn add_rows(e: &StructElement, out: &mut HashMap<*const StructElement, (usize, Vec<Slot>)>) {
    if e.standard == "Table" {
        let mut row = 0;
        table::tagged_grid(e, |tr, slots| {
            out.insert(tr, (row, slots.to_vec()));
            row += 1;
        });
    }
    for k in &e.children {
        if let StructKid::Element(e) = k {
            add_rows(e, out);
        }
    }
}

/// `None`, with `content` untouched, when no element points at content on this page.
pub(crate) fn draft(
    content: &mut PageContent,
    tree: &Tree,
    page: &Page,
    params: &Params,
) -> Result<Option<Draft>, Error> {
    let mut keys = HashSet::new();
    for e in tree.roots(page.index()) {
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
        in_cell: false,
        replaced: false,
        sets: Vec::new(),
        diagnostics,
    };
    let mut flow = Flow::default();
    for e in tree.roots(page.index()) {
        walk.element(e, &mut flow, 0);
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

/// The marked content of `page` under `e`.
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
        start: Option<usize>,
        items: Vec<Vec<Block>>,
    },
    Table(Vec<TableCell>),
    Image {
        node: Node,
        bbox: Rect,
    },
}

/// The upright lines of all sets, and which are of each.
struct Lines<'a> {
    all: Vec<&'a Line>,
    sets: Vec<Range<usize>>,
}

impl<'a> Lines<'a> {
    fn new(layouts: &'a [Vec<Layout>]) -> Self {
        let (mut all, mut sets) = (Vec::new(), Vec::new());
        for set in layouts {
            let start = all.len();
            let blocks = set.first().into_iter().flat_map(|l| &l.blocks);
            all.extend(blocks.flat_map(|b| &b.lines));
            sets.push(start..all.len());
        }
        Lines { all, sets }
    }
}

struct TableCell {
    /// Within the whole table.
    row: usize,
    place: Slot,
    header: bool,
    blocks: Vec<Block>,
}

struct ListItem {
    label: Vec<Part>,
    /// The label's text, if it has one.
    text: Option<String>,
    blocks: Vec<Block>,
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
    /// Inside a table cell, whose text is on one line.
    in_cell: bool,
    /// Inside an element whose `/ActualText` replaced its content.
    replaced: bool,
    sets: Vec<Vec<usize>>,
    diagnostics: Vec<Diagnostic>,
}

impl Walk<'_> {
    fn element(&mut self, e: &StructElement, flow: &mut Flow, sects: usize) {
        let role = e.standard.as_str();
        match role {
            "Artifact" => {
                for i in self.under(e, &|_| false) {
                    hide(self.content, i);
                }
                return;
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
            "Table" => self.table(e, flow, sects),
            "L" => self.list(e, flow, sects),
            _ => self.kids(e, flow, sects + usize::from(role == "Sect")),
        }
        self.replaced = replaced;
        if !inline {
            self.close(flow);
            flow.level = outer;
        }
    }

    fn kids(&mut self, e: &StructElement, flow: &mut Flow, sects: usize) {
        for k in self.tree.kids(e, self.page.index()) {
            self.kid(k, flow, sects);
        }
    }

    fn kid(&mut self, k: &StructKid, flow: &mut Flow, sects: usize) {
        match k {
            StructKid::Element(e) => self.element(e, flow, sects),
            StructKid::MarkedContent(m) => self.read(m, flow),
            StructKid::Object(_) => {}
        }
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
        for k in self.tree.kids(e, self.page.index()) {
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
        let under = self.under(e, &|_| false);
        let unread = under.iter().all(|i| !self.used[*i]);
        let mut glyphs: Vec<usize> = under
            .into_iter()
            .flat_map(|i| self.owned(i))
            .filter(|g| !self.consumed[*g])
            .collect();
        glyphs.sort_unstable();
        glyphs.dedup();
        if glyphs.is_empty() && unread {
            flow.run.push(Piece::Text(text.to_owned()));
        }
        draft::replace_text(&mut self.content.glyphs, glyphs, text);
    }

    fn parts(&mut self, run: Vec<Piece>) -> Vec<Part> {
        let part = |piece| match piece {
            Piece::Glyphs(glyphs) => {
                self.sets.push(glyphs);
                Part::Set(self.sets.len() - 1)
            }
            Piece::Text(text) => Part::Text(text),
        };
        run.into_iter().map(part).collect()
    }

    /// Ends the open block.
    fn close(&mut self, flow: &mut Flow) {
        let parts = self.parts(std::mem::take(&mut flow.run));
        if !parts.is_empty() {
            let level = flow.level;
            flow.blocks.push(Block::Text { level, parts });
        }
        flow.blocks.append(&mut flow.held);
    }

    fn figure(&mut self, e: &StructElement, flow: &mut Flow, sects: usize) {
        let mut bbox: Option<Rect> = None;
        let mut index = None;
        for i in self.under(e, &stands_alone) {
            if std::mem::replace(&mut self.used[i], true) {
                continue;
            }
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
            let image = Block::Image { node, bbox };
            match flow.run.is_empty() {
                true => flow.blocks.push(image),
                false => flow.held.push(image),
            }
        }
        self.kept(e, flow, sects);
    }

    /// Reads what a figure holds besides its picture.
    fn kept(&mut self, e: &StructElement, flow: &mut Flow, sects: usize) {
        for k in self.tree.kids(e, self.page.index()) {
            match k {
                StructKid::Element(k) if stands_alone(&k.standard) => self.element(k, flow, sects),
                StructKid::Element(k) => self.kept(k, flow, sects),
                _ => {}
            }
        }
    }

    fn list(&mut self, e: &StructElement, flow: &mut Flow, sects: usize) {
        let mut items: Vec<ListItem> = Vec::new();
        for k in self.tree.kids(e, self.page.index()) {
            match k {
                StructKid::Element(k) if k.standard == "LI" => {
                    let item = self.item(k, sects);
                    items.push(item);
                }
                StructKid::Element(k) if k.standard == "L" => {
                    let mut inner = Flow::default();
                    self.element(k, &mut inner, sects);
                    match items.last_mut() {
                        Some(last) => last.blocks.append(&mut inner.blocks),
                        None => items.push(ListItem {
                            label: Vec::new(),
                            text: None,
                            blocks: inner.blocks,
                        }),
                    }
                }
                k => self.kid(k, flow, sects),
            }
        }
        self.close(flow);
        let labels: Vec<_> = items.iter().map(|i| i.text.as_deref()).collect();
        let start = first_number(&labels).filter(|_| !self.in_cell);
        let bullets = repeated_bullet(&labels);
        let items = items.into_iter().map(|i| {
            let mut blocks = i.blocks;
            let shown = start.is_some() || bullets || i.text.as_deref().is_none_or(is_bullet);
            if !shown {
                match blocks.first_mut() {
                    Some(Block::Text { parts, .. }) => drop(parts.splice(0..0, i.label)),
                    _ => blocks.insert(
                        0,
                        Block::Text {
                            level: None,
                            parts: i.label,
                        },
                    ),
                }
            }
            blocks
        });
        let items = items.collect();
        flow.blocks.push(Block::List { start, items });
    }

    fn item(&mut self, e: &StructElement, sects: usize) -> ListItem {
        let mut flow = Flow::default();
        let mut label = Flow::default();
        let replaced = self.replaced;
        self.replace(e, &mut flow);
        for k in self.tree.kids(e, self.page.index()) {
            match k {
                // Replacement text sits in the item's first glyph, which can be the label's.
                StructKid::Element(k) if k.standard == "Lbl" && !self.replaced => {
                    self.element(k, &mut label, sects);
                    flow.blocks.append(&mut label.blocks);
                    flow.held.append(&mut label.held);
                }
                k => self.kid(k, &mut flow, sects),
            }
        }
        self.replaced = replaced;
        self.close(&mut flow);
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
        ListItem {
            text: (!label.run.is_empty()).then_some(text),
            label: self.parts(label.run),
            blocks: flow.blocks,
        }
    }

    fn table(&mut self, e: &StructElement, flow: &mut Flow, sects: usize) {
        let (tree, page) = (self.tree, self.page.index());
        let mut rows = Vec::new();
        for k in tree.kids(e, page) {
            match k {
                StructKid::Element(k) if k.standard == "TR" => rows.push(k),
                StructKid::Element(k)
                    if matches!(k.standard.as_str(), "THead" | "TBody" | "TFoot") =>
                {
                    for k in tree.kids(k, page) {
                        match k {
                            StructKid::Element(k) if k.standard == "TR" => rows.push(k),
                            k => self.kid(k, flow, sects),
                        }
                    }
                }
                k => self.kid(k, flow, sects),
            }
        }
        let outer = std::mem::replace(&mut self.in_cell, true);
        let mut cells = Vec::new();
        let mut images = Vec::new();
        for tr in rows {
            let Some((row, places)) = tree.rows.get(&Arc::as_ptr(tr)) else {
                continue;
            };
            let mut places = places.iter();
            for k in &tr.children {
                let StructKid::Element(cell) = k else {
                    continue;
                };
                if !matches!(cell.standard.as_str(), "TH" | "TD") {
                    continue;
                }
                let Some(place) = places.next() else {
                    break;
                };
                let mut inner = Flow::default();
                let replaced = self.replaced;
                self.replace(cell, &mut inner);
                self.kids(cell, &mut inner, sects);
                self.replaced = replaced;
                self.close(&mut inner);
                take_images(&mut inner.blocks, &mut images);
                cells.push(TableCell {
                    row: *row,
                    place: *place,
                    header: cell.standard == "TH",
                    blocks: inner.blocks,
                });
            }
        }
        self.in_cell = outer;
        self.close(flow);
        flow.blocks.push(Block::Table(cells));
        flow.blocks.append(&mut images);
    }

    /// Groups the collected glyphs, and adds what no element reached.
    fn finish(mut self, blocks: Vec<Block>) -> Result<Draft, Error> {
        let page = self.page;
        let diagnostics = &mut self.diagnostics;
        let layouts = draft::group(self.content, page, self.params, &self.sets, diagnostics)?;
        let lines = Lines::new(&layouts);
        let blocks = blocks.into_iter().filter_map(|b| {
            let ends = self.ends(&b, &lines);
            let (node, bbox) = self.fill(b, &layouts)?;
            Some(Item {
                bbox,
                kind: Kind::Node(node),
                ends,
            })
        });
        let mut items: Vec<Item> = blocks.collect();
        for (g, consumed) in self.content.glyphs.iter_mut().zip(&self.consumed) {
            g.hidden |= consumed;
        }
        let (rest, _) =
            draft::text_items(self.content, page, self.params, None, &mut self.diagnostics)?;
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
            wide: Default::default(),
            bold: 0,
            italic: 0,
            diagnostics: self.diagnostics,
        })
    }

    /// The ends of a paragraph.
    fn ends(&self, block: &Block, lines: &Lines) -> Option<Ends> {
        let Block::Text { level: None, parts } = block else {
            return None;
        };
        let at = |part: Option<&Part>| match part? {
            Part::Set(i) => lines.sets.get(*i).filter(|r| !r.is_empty()),
            Part::Text(_) => None,
        };
        let (first, last) = (at(parts.first())?.start, at(parts.last())?.end - 1);
        let own = lines.all.get(first..=last).unwrap_or_default();
        let size = draft::main_size(&draft::count_sizes(
            own.iter().flat_map(|l| draft::shown(l, self.content)),
        ));
        Ends::new(&lines.all, first, last, size, self.content)
    }

    /// The finished node and its box; `None` when it has no content.
    fn fill(&self, block: Block, layouts: &[Vec<Layout>]) -> Option<(Node, Option<Rect>)> {
        let (mut lines, mut bbox) = (Vec::new(), None);
        self.lines(&block, layouts, &mut lines, &mut bbox);
        let node = match block {
            Block::Text { level, .. } => {
                let text = Some(join_lines(lines)).filter(|t| !t.is_empty())?;
                match level {
                    Some(level) => Node::Heading { level, text },
                    None => Node::Paragraph { text },
                }
            }
            Block::List { start, items } => {
                let items = items.into_iter().map(|item| {
                    let blocks = item.into_iter().filter_map(|b| self.fill(b, layouts));
                    let mut nodes: Vec<Node> = blocks.map(|(node, _)| node).collect();
                    if let Some(Node::Paragraph { text }) = nodes.first_mut() {
                        *text = without_bullet(text).to_owned();
                    }
                    nodes
                });
                let mut items: Vec<Vec<Node>> = items.collect();
                if start.is_none() || items.iter().all(Vec::is_empty) {
                    items.retain(|i| !i.is_empty());
                }
                (!items.is_empty()).then_some(Node::List { start, items })?
            }
            Block::Table(cells) => Node::Table(self.fill_table(&cells, layouts)?),
            Block::Image { node, .. } => node,
        };
        Some((node, bbox))
    }

    /// Collects the lines of text in a block, and widens `bbox` to hold it.
    fn lines<'a>(
        &self,
        block: &'a Block,
        layouts: &'a [Vec<Layout>],
        out: &mut Vec<&'a str>,
        bbox: &mut Option<Rect>,
    ) {
        match block {
            Block::Text { parts, .. } => {
                for part in parts {
                    match part {
                        Part::Set(i) => {
                            let blocks = layouts[*i].iter().flat_map(|l| &l.blocks);
                            out.extend(blocks.flat_map(|b| &b.lines).map(|l| l.text.as_str()));
                            let set = self.sets[*i].iter().copied();
                            let display = self.page.display_matrix();
                            let here = draft::glyphs_box(self.content, &display, set);
                            *bbox = here.into_iter().chain(*bbox).reduce(draft::union);
                        }
                        Part::Text(text) => out.push(text),
                    }
                }
            }
            Block::List { items, .. } => {
                for b in items.iter().flatten() {
                    self.lines(b, layouts, out, bbox);
                }
            }
            Block::Table(cells) => {
                for b in cells.iter().flat_map(|c| &c.blocks) {
                    self.lines(b, layouts, out, bbox);
                }
            }
            Block::Image { bbox: here, .. } => {
                *bbox = Some(bbox.map_or(*here, |b| draft::union(b, *here)));
            }
        }
    }

    /// `None` when no cell has text. Its rows are numbered from the first one on this page.
    fn fill_table(&self, cells: &[TableCell], layouts: &[Vec<Layout>]) -> Option<Table> {
        let mut rows: Vec<usize> = cells.iter().map(|c| c.row).collect();
        rows.dedup();
        let at = |row: usize| rows.partition_point(|r| *r < row);
        let filled = cells.iter().map(|c| {
            let mut lines = Vec::new();
            for b in &c.blocks {
                self.lines(b, layouts, &mut lines, &mut None);
            }
            let row = at(c.row);
            let end = at(c.row.saturating_add(c.place.row_span));
            Cell {
                row,
                col: c.place.col,
                row_span: end.saturating_sub(row).max(1),
                col_span: c.place.col_span,
                header: c.header,
                text: join_lines(lines),
            }
        });
        let filled: Vec<Cell> = filled.collect();
        let ends = filled.iter().map(|c| c.col.saturating_add(c.col_span));
        let table = Table {
            rows: rows.len(),
            cols: ends.max()?,
            cells: filled,
        };
        table
            .cells
            .iter()
            .any(|c| !c.text.is_empty())
            .then_some(table)
    }
}

/// Moves the pictures out of a cell's blocks: a cell holds only text.
fn take_images(blocks: &mut Vec<Block>, out: &mut Vec<Block>) {
    for mut b in std::mem::take(blocks) {
        match &mut b {
            Block::Image { .. } => {
                out.push(b);
                continue;
            }
            Block::List { items, .. } => items.iter_mut().for_each(|i| take_images(i, out)),
            Block::Text { .. } | Block::Table(_) => {}
        }
        blocks.push(b);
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
