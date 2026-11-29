//! The content-stream interpreter (§8, §9).

pub(crate) mod color;
mod marked;
pub(crate) mod state;
pub(crate) mod text;

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use pawdf_core::{
    DiagnosticKind, Diagnostics, Dict, File, Location, MAX_DECODED_LEN, MAX_OPERANDS, Object,
    Operation, Origin, Ref, Stream, parse_content,
};

use crate::dest::entry;
use crate::document::{Inner, Page, numbers, refs};
use crate::font::Font;
use crate::geom::{Matrix, Point, Rect};
use crate::image::{ImageParts, expand_inline, read_image};
use crate::model::{ContentOptions, FillRule, Image, PageContent, Path, Segment};
use crate::oc;
use color::{Space, device_space, resolve_space};
use state::{FontKey, GraphicsState, matrix, name, nums};

const MAX_Q_DEPTH: usize = 256;
const MAX_FORM_DEPTH: usize = 32;
/// Operations executed per pass, counting every form invocation. Forms that draw each
/// other several times form a DAG that cycle and depth checks do not bound.
const MAX_OPERATIONS: usize = 1 << 22;
/// Image bytes returned per pass. Each placement owns its data, so a small file placing
/// one large image many times would otherwise ask for unbounded memory.
const MAX_IMAGE_BYTES: usize = MAX_DECODED_LEN;
/// Glyphs returned per pass. One `Tj` costs one operation but emits a glyph per code, so
/// a form showing a long string drawn many times would otherwise ask for unbounded memory.
const MAX_GLYPHS: usize = 1 << 20;
/// Path segments built per pass. One `re` costs one operation but adds five segments, and
/// every painted path keeps its own copy.
const MAX_SEGMENTS: usize = 1 << 21;

impl Page {
    /// Extracts glyphs, painted paths, and images. Never fails: problems become
    /// [`PageContent::diagnostics`].
    pub fn content(&self) -> PageContent {
        self.content_with(&ContentOptions::default())
    }

    /// [`Page::content`], extracting only what `options` asks for.
    pub fn content_with(&self, options: &ContentOptions) -> PageContent {
        let file = &self.doc.file;
        let resources = self.info.resources.as_deref().and_then(Object::as_dict);
        let mut interp = Interp::new(&self.doc, resources);
        interp.decode_images = options.images;
        let streams = content_streams(file, self.info.obj, &mut interp.diags);
        let end = streams
            .last()
            .map(|&obj| Location::Stream { obj, offset: 0 });
        let mut carry: Vec<Object> = Vec::new();
        let mut carry_at = None;
        let mut carry_capped = false;
        for r in streams {
            let Some(parsed) = interp.parse_stream(r) else {
                continue;
            };
            if carry.is_empty() && parsed.last().is_none_or(|o| !o.operator.is_empty()) {
                interp.run(&parsed);
                continue;
            }
            let mut ops = Vec::clone(&parsed);
            if !carry.is_empty()
                && let Some(first) = ops.first_mut()
            {
                carry.append(&mut first.operands);
                first.operands = std::mem::take(&mut carry);
            }
            if ops.last().is_some_and(|o| o.operator.is_empty())
                && let Some(last) = ops.pop()
            {
                carry = last.operands;
                carry_at = Some(last.location);
                // Operands-only streams referenced many times would grow the carry without bound.
                if carry.len() > MAX_OPERANDS {
                    carry.truncate(MAX_OPERANDS);
                    if !carry_capped {
                        carry_capped = true;
                        interp.diags.push(DiagnosticKind::BadObject, last.location);
                    }
                }
            }
            interp.run(&ops);
        }
        if let Some(at) = carry_at.filter(|_| !carry.is_empty()) {
            interp.diags.push(DiagnosticKind::BadOperands, at);
        }
        if let Some(at) = end {
            interp.close_marked(at);
        }
        interp.finish()
    }
}

/// The page's `/Contents` stream references, in order.
fn content_streams(file: &File, page: Ref, diags: &mut Diagnostics) -> Vec<Ref> {
    let Some(dict) = file.resolve(page).as_dict() else {
        return Vec::new();
    };
    let mut bad = || diags.push(DiagnosticKind::BadPageTree, Location::Object(page));
    match dict.get(b"Contents") {
        Some(Object::Ref(r)) => match file.resolve(*r) {
            Object::Array(a) => refs(a, bad),
            _ => vec![*r],
        },
        Some(Object::Array(a)) => refs(a, bad),
        None | Some(Object::Null) => Vec::new(),
        Some(_) => {
            bad();
            Vec::new()
        }
    }
}

pub(crate) struct Interp<'a> {
    pub doc: &'a Inner,
    pub file: &'a File,
    pub gs: GraphicsState,
    stack: Vec<GraphicsState>,
    pub out: PageContent,
    pub diags: Diagnostics,
    /// Active `/Resources`, innermost last.
    pub resources: Vec<Option<&'a Dict>>,
    path: Vec<Segment>,
    current: Option<Point>,
    subpath_start: Option<Point>,
    /// `BX`/`EX` nesting: unknown operators are expected inside (§8.2).
    compat: usize,
    q_limit_reported: bool,
    /// `q`s past [`MAX_Q_DEPTH`] that saved nothing, so their `Q`s must not pop.
    q_dropped: usize,
    pub in_text: bool,
    pub tm: Matrix,
    pub tlm: Matrix,
    pub fallback: Arc<Font>,
    pub font_index: HashMap<FontKey, usize>,
    /// Fonts already used in this pass.
    pub pass_fonts: HashMap<FontKey, Arc<Font>>,
    pub unmapped_reported: HashSet<FontKey>,
    pub bad_code_reported: HashSet<FontKey>,
    pub no_font_reported: bool,
    /// Forms being drawn, innermost last, to cut cycles.
    form_stack: Vec<Ref>,
    /// `Q` cannot pop states saved outside the current form.
    stack_floor: usize,
    /// Parsed streams by object, so repeated forms and `/Contents` entries decode once.
    parsed: HashMap<Ref, Option<Rc<Vec<Operation>>>>,
    ops_left: usize,
    segments_left: usize,
    segment_budget_reported: bool,
    decode_images: bool,
    /// Decoded image XObjects by object, so repeated placements decode once.
    images: HashMap<Ref, Option<Rc<ImageParts>>>,
    image_bytes_left: usize,
    image_budget_reported: bool,
    pub glyphs_left: usize,
    pub glyph_budget_reported: bool,
    /// Marked content open in the current content stream.
    marked: marked::Stack,
    /// Open sequences reporting `/ActualText`, across forms.
    actual_open: usize,
    marked_limit_reported: bool,
    marked_text_left: usize,
    /// `W` or `W*` seen; the path is intersected into the clip when it is painted.
    pending_clip: bool,
    /// Union of the glyph boxes shown in a clip render mode in the current text object.
    pub text_clip: Option<Rect>,
    oc: Option<oc::Visibility<'a>>,
    /// Open optional content scopes that are off: `BDC /OC` sequences and XObjects with `/OC`.
    pub hidden: usize,
}

impl<'a> Interp<'a> {
    pub fn new(doc: &'a Inner, resources: Option<&'a Dict>) -> Self {
        Interp {
            doc,
            file: &doc.file,
            gs: GraphicsState::default(),
            stack: Vec::new(),
            out: PageContent::default(),
            diags: Diagnostics::new(),
            resources: vec![resources],
            path: Vec::new(),
            current: None,
            subpath_start: None,
            compat: 0,
            q_limit_reported: false,
            q_dropped: 0,
            in_text: false,
            tm: Matrix::IDENTITY,
            tlm: Matrix::IDENTITY,
            fallback: Arc::new(Font::fallback()),
            font_index: HashMap::new(),
            pass_fonts: HashMap::new(),
            unmapped_reported: HashSet::new(),
            bad_code_reported: HashSet::new(),
            no_font_reported: false,
            form_stack: Vec::new(),
            stack_floor: 0,
            parsed: HashMap::new(),
            ops_left: MAX_OPERATIONS,
            segments_left: MAX_SEGMENTS,
            segment_budget_reported: false,
            decode_images: true,
            images: HashMap::new(),
            image_bytes_left: MAX_IMAGE_BYTES,
            image_budget_reported: false,
            glyphs_left: MAX_GLYPHS,
            glyph_budget_reported: false,
            marked: marked::Stack::default(),
            actual_open: 0,
            marked_limit_reported: false,
            marked_text_left: marked::MAX_MARKED_TEXT,
            pending_clip: false,
            text_clip: None,
            oc: None,
            hidden: 0,
        }
    }

    pub fn finish(mut self) -> PageContent {
        self.out.diagnostics = self.diags.into_vec();
        self.out
    }

    /// Decodes and parses one content stream; `None` if it is not a usable stream.
    pub fn parse_stream(&mut self, r: Ref) -> Option<Rc<Vec<Operation>>> {
        if let Some(cached) = self.parsed.get(&r) {
            return cached.clone();
        }
        let parsed = self.parse_stream_uncached(r).map(Rc::new);
        self.parsed.insert(r, parsed.clone());
        parsed
    }

    fn parse_stream_uncached(&mut self, r: Ref) -> Option<Vec<Operation>> {
        let at = Location::Stream { obj: r, offset: 0 };
        let Object::Stream(s) = self.file.resolve(r) else {
            self.diags.push(DiagnosticKind::BadObject, at);
            return None;
        };
        let before = self.diags.as_slice().len();
        let decoded = s.decode(at, &mut self.diags);
        let unknown = self
            .diags
            .as_slice()
            .get(before..)
            .unwrap_or_default()
            .iter()
            .any(|d| d.kind == DiagnosticKind::UnknownFilter);
        // Undecodable bytes would only yield garbage operators; partial Flate output is kept.
        if unknown {
            return None;
        }
        if decoded.codec.is_some() {
            self.diags.push(DiagnosticKind::UnknownFilter, at);
            return None;
        }
        Some(parse_content(
            &decoded.data,
            Origin::Stream(r),
            &mut self.diags,
        ))
    }

    /// The named entry of a resource category, resolved.
    pub fn resource(&self, category: &[u8], key: &[u8]) -> Option<&'a Object> {
        Some(self.file.deref(self.resource_entry(category, key)?))
    }

    /// The named entry of a resource category as written (possibly a reference).
    pub fn resource_entry(&self, category: &[u8], key: &[u8]) -> Option<&'a Object> {
        let res = (*self.resources.last()?)?;
        self.file.deref(res.get(category)?).as_dict()?.get(key)
    }

    pub fn run(&mut self, ops: &[Operation]) {
        for op in ops {
            if self.ops_left == 0 {
                return;
            }
            self.ops_left -= 1;
            if self.ops_left == 0 {
                self.bad(DiagnosticKind::RecursionLimit, op);
            }
            self.op(op);
        }
    }

    fn bad(&mut self, kind: DiagnosticKind, op: &Operation) {
        self.diags.push(kind, op.location);
    }

    fn op(&mut self, op: &Operation) {
        // §8.5.4: `W`/`W*` go between a path's construction and its painting operator. More
        // construction is tolerated; anything else drops the clip so it cannot reach a later,
        // unrelated path.
        if self.pending_clip
            && !matches!(
                op.operator.as_slice(),
                b"m" | b"l"
                    | b"c"
                    | b"v"
                    | b"y"
                    | b"h"
                    | b"re"
                    | b"W"
                    | b"W*"
                    | b"S"
                    | b"s"
                    | b"f"
                    | b"F"
                    | b"f*"
                    | b"B"
                    | b"B*"
                    | b"b"
                    | b"b*"
                    | b"n"
            )
        {
            self.pending_clip = false;
            self.bad(DiagnosticKind::MisplacedOperator, op);
        }
        if let Some(ok) = self.text_op(op) {
            if !ok {
                self.bad(DiagnosticKind::BadOperands, op);
            }
            return;
        }
        if let Some(ok) = self.marked_op(op) {
            if !ok {
                self.bad(DiagnosticKind::BadOperands, op);
            }
            return;
        }
        let args = op.operands.as_slice();
        let ok = match op.operator.as_slice() {
            b"q" => {
                if self.stack.len() < MAX_Q_DEPTH {
                    self.stack.push(self.gs.clone());
                } else {
                    self.q_dropped += 1;
                    if !self.q_limit_reported {
                        self.q_limit_reported = true;
                        self.bad(DiagnosticKind::RecursionLimit, op);
                    }
                }
                true
            }
            b"Q" if self.q_dropped > 0 => {
                self.q_dropped -= 1;
                true
            }
            b"Q" => {
                let saved = if self.stack.len() > self.stack_floor {
                    self.stack.pop()
                } else {
                    None
                };
                match saved {
                    Some(gs) => self.gs = gs,
                    None => self.bad(DiagnosticKind::UnbalancedRestore, op),
                }
                true
            }
            b"Do" => match name(args) {
                Some(n) => {
                    self.do_xobject(n, op);
                    true
                }
                None => false,
            },
            b"BI" => match args {
                [stray @ .., Object::Stream(s)] => {
                    if self.decode_images {
                        let s = Stream::new(expand_inline(&s.dict), s.raw().to_vec());
                        self.place_image(&s, None, op.location, None);
                    }
                    stray.is_empty()
                }
                _ => false,
            },
            b"cm" => nums::<6>(args)
                .map(|m| self.gs.ctm = matrix(m).concat(&self.gs.ctm))
                .is_some(),
            b"w" => nums::<1>(args).map(|[w]| self.gs.line_width = w).is_some(),
            b"gs" => match name(args) {
                Some(n) => {
                    self.ext_gstate(n, op);
                    true
                }
                None => false,
            },
            b"CS" | b"cs" => match name(args) {
                Some(n) => {
                    self.set_space(n, op.operator == b"CS", op);
                    true
                }
                None => false,
            },
            b"SC" | b"SCN" => self.set_color(args, true),
            b"sc" | b"scn" => self.set_color(args, false),
            b"G" | b"g" | b"RG" | b"rg" | b"K" | b"k" => {
                let space = match op.operator.as_slice() {
                    b"G" | b"g" => Space::Gray,
                    b"RG" | b"rg" => Space::Rgb,
                    _ => Space::Cmyk,
                };
                let stroke = op.operator[0].is_ascii_uppercase();
                match space.color(args) {
                    Some(c) => {
                        self.put_color(space, c, stroke);
                        true
                    }
                    None => false,
                }
            }
            b"m" => nums::<2>(args)
                .map(|[x, y]| {
                    let p = Point { x, y };
                    self.push_path(&[Segment::MoveTo(p)], op.location);
                    self.current = Some(p);
                    self.subpath_start = Some(p);
                })
                .is_some(),
            b"l" => match (nums::<2>(args), self.current) {
                (Some([x, y]), Some(_)) => {
                    let p = Point { x, y };
                    self.push_path(&[Segment::LineTo(p)], op.location);
                    self.current = Some(p);
                    true
                }
                _ => false,
            },
            b"c" | b"v" | b"y" => self.curve(op.operator[0], args, op.location),
            b"h" => {
                if self.current.is_some() {
                    self.push_path(&[Segment::Close], op.location);
                    self.current = self.subpath_start;
                }
                true
            }
            b"re" => nums::<4>(args)
                .map(|[x, y, w, h]| {
                    let p = |x, y| Point { x, y };
                    self.push_path(
                        &[
                            Segment::MoveTo(p(x, y)),
                            Segment::LineTo(p(x + w, y)),
                            Segment::LineTo(p(x + w, y + h)),
                            Segment::LineTo(p(x, y + h)),
                            Segment::Close,
                        ],
                        op.location,
                    );
                    self.current = Some(p(x, y));
                    self.subpath_start = Some(p(x, y));
                })
                .is_some(),
            b"S" => self.paint(op.location, false, true, None),
            b"s" => self.paint(op.location, true, true, None),
            b"f" | b"F" => self.paint(op.location, false, false, Some(FillRule::NonZero)),
            b"f*" => self.paint(op.location, false, false, Some(FillRule::EvenOdd)),
            b"B" => self.paint(op.location, false, true, Some(FillRule::NonZero)),
            b"B*" => self.paint(op.location, false, true, Some(FillRule::EvenOdd)),
            b"b" => self.paint(op.location, true, true, Some(FillRule::NonZero)),
            b"b*" => self.paint(op.location, true, true, Some(FillRule::EvenOdd)),
            b"n" => self.paint(op.location, false, false, None),
            b"W" | b"W*" => {
                self.pending_clip = true;
                true
            }
            b"BX" => {
                self.compat += 1;
                true
            }
            b"EX" => {
                self.compat = self.compat.saturating_sub(1);
                true
            }
            // Marked-content points, shading, and line style are ignored.
            b"sh" | b"MP" | b"DP" | b"d" | b"i" | b"j" | b"J" | b"M" | b"ri" | b"d0" | b"d1" => {
                true
            }
            b"" => false,
            _ => {
                if self.compat == 0 {
                    self.bad(DiagnosticKind::UnknownOperator, op);
                }
                true
            }
        };
        if !ok {
            self.bad(DiagnosticKind::BadOperands, op);
        }
    }

    fn do_xobject(&mut self, key: &[u8], op: &Operation) {
        let stream = match self.resource_entry(b"XObject", key) {
            Some(Object::Ref(r)) => match self.file.resolve(*r) {
                Object::Stream(s) => Some((*r, s)),
                _ => None,
            },
            _ => None,
        };
        let Some((r, s)) = stream else {
            self.bad(DiagnosticKind::MissingResource, op);
            return;
        };
        // §8.11.3.3: `/OC` on a form or image XObject.
        let hides = entry(&s.dict, b"OC")
            .is_some_and(|oc| self.oc_hides(oc, Location::Stream { obj: r, offset: 0 }));
        self.hidden += usize::from(hides);
        match s.dict.get(b"Subtype").and_then(Object::as_name) {
            Some(b"Image") => {
                let name = String::from_utf8_lossy(key).into_owned();
                self.place_image(
                    s,
                    Some(name),
                    Location::Stream { obj: r, offset: 0 },
                    Some(r),
                );
            }
            Some(b"Form") => self.run_form(r, s, op),
            _ => self.diags.push(
                DiagnosticKind::BadObject,
                Location::Stream { obj: r, offset: 0 },
            ),
        }
        self.hidden -= usize::from(hides);
    }

    /// Whether the `/OC` value `oc` turns its content off (§8.11.2).
    fn oc_hides(&mut self, oc: &Object, at: Location) -> bool {
        oc::hides(&mut self.oc, self.doc, oc, at, &mut self.diags)
    }

    /// Decodes an image stream, resolving named color spaces in the current resources.
    fn read_image(&mut self, s: &Stream, at: Location) -> Option<ImageParts> {
        let file = self.file;
        let mut diags = std::mem::take(&mut self.diags);
        let mut space = |obj: &Object, diags: &mut Diagnostics| match file.deref(obj) {
            Object::Name(n) => device_space(n.as_bytes()).or_else(|| {
                let cs = self.resource(b"ColorSpace", n.as_bytes())?;
                resolve_space(file, cs, at, diags)
            }),
            other => resolve_space(file, other, at, diags),
        };
        let parts = read_image(file, s, at, &mut space, true, &mut diags);
        self.diags = diags;
        parts
    }

    /// Emits one image placement. `name` is `None` for inline images.
    fn place_image(&mut self, s: &Stream, name: Option<String>, at: Location, obj: Option<Ref>) {
        if !self.decode_images {
            return;
        }
        let cached = obj.and_then(|r| self.images.get(&r).cloned());
        let parts = match cached {
            Some(parts) => parts,
            None => {
                let parts = self.read_image(s, at).map(Rc::new);
                if let Some(r) = obj {
                    self.images.insert(r, parts.clone());
                }
                parts
            }
        };
        let Some(p) = parts else {
            return;
        };
        let bytes = p.data_len();
        if bytes > self.image_bytes_left {
            if !self.image_budget_reported {
                self.image_budget_reported = true;
                self.diags.push(DiagnosticKind::BadImage, at);
            }
            return;
        }
        self.image_bytes_left -= bytes;
        // ponytail: each placement owns a copy of the decoded data, bounded by the per-pass
        // byte budget; share it (Arc in the public type) if memory matters.
        let p = ImageParts::clone(&p);
        let ctm = self.gs.ctm;
        self.out.images.push(Image {
            clip: self.gs.clip,
            inline: name.is_none(),
            name,
            ctm,
            bbox: ctm.transform_rect(Rect {
                x0: 0.,
                y0: 0.,
                x1: 1.,
                y1: 1.,
            }),
            width: p.width,
            height: p.height,
            bpc: p.bpc,
            color_space: p.color_space,
            image_mask: p.image_mask,
            decode: p.decode,
            data: p.data,
            smask: p.smask,
            hidden: self.hidden > 0,
        });
    }

    /// Draws a Form XObject (§8.10) with its own `/Matrix` and resources.
    fn run_form(&mut self, r: Ref, s: &'a Stream, op: &Operation) {
        if self.form_stack.contains(&r) || self.form_stack.len() >= MAX_FORM_DEPTH {
            self.bad(DiagnosticKind::RecursionLimit, op);
            return;
        }
        let file = self.file;
        let m = s
            .dict
            .get(b"Matrix")
            .map(|m| numbers::<6>(file, m).map(matrix));
        let m = match m {
            Some(Some(m)) => m,
            Some(None) => {
                let at = Location::Stream { obj: r, offset: 0 };
                self.diags.push(DiagnosticKind::BadObject, at);
                Matrix::IDENTITY
            }
            None => Matrix::IDENTITY,
        };
        let res = match s
            .dict
            .get(b"Resources")
            .and_then(|o| file.deref(o).as_dict())
        {
            Some(d) => Some(d),
            None => self.resources.last().copied().flatten(),
        };
        let Some(ops) = self.parse_stream(r) else {
            return;
        };
        let saved = (
            self.gs.clone(),
            self.stack_floor,
            self.in_text,
            self.tm,
            self.tlm,
            self.compat,
            std::mem::take(&mut self.q_dropped),
            std::mem::take(&mut self.marked),
            std::mem::take(&mut self.pending_clip),
            self.text_clip.take(),
        );
        self.stack_floor = self.stack.len();
        self.gs.ctm = m.concat(&self.gs.ctm);
        // §8.10.1: the form's bounding box clips its content.
        if let Some([x0, y0, x1, y1]) = s.dict.get(b"BBox").and_then(|b| numbers::<4>(file, b)) {
            self.clip_to(
                self.gs
                    .ctm
                    .transform_rect(Rect::from_corners(x0, y0, x1, y1)),
                op.location,
            );
        }
        self.resources.push(res);
        self.form_stack.push(r);
        self.in_text = false;
        self.tm = Matrix::IDENTITY;
        self.tlm = Matrix::IDENTITY;
        self.compat = 0;
        self.run(&ops);
        // §14.6: marked content does not cross a form's boundary.
        self.close_marked(op.location);
        self.form_stack.pop();
        self.resources.pop();
        self.stack.truncate(self.stack_floor);
        (
            self.gs,
            self.stack_floor,
            self.in_text,
            self.tm,
            self.tlm,
            self.compat,
            self.q_dropped,
            self.marked,
            self.pending_clip,
            self.text_clip,
        ) = saved;
    }

    fn curve(&mut self, kind: u8, args: &[Object], at: Location) -> bool {
        let Some(cur) = self.current else {
            return false;
        };
        let p = |x, y| Point { x, y };
        let seg = match kind {
            b'c' => nums::<6>(args).map(|[a, b, c, d, e, f]| (p(a, b), p(c, d), p(e, f))),
            b'v' => nums::<4>(args).map(|[c, d, e, f]| (cur, p(c, d), p(e, f))),
            _ => nums::<4>(args).map(|[a, b, e, f]| (p(a, b), p(e, f), p(e, f))),
        };
        match seg {
            Some((c1, c2, end)) => {
                self.push_path(&[Segment::CurveTo(c1, c2, end)], at);
                self.current = Some(end);
                true
            }
            None => false,
        }
    }

    /// Adds to the current path within [`MAX_SEGMENTS`]; past it, segments are dropped and
    /// reported once.
    fn push_path(&mut self, segments: &[Segment], at: Location) {
        if self.path.len() + segments.len() > self.segments_left {
            if !self.segment_budget_reported {
                self.segment_budget_reported = true;
                self.diags.push(DiagnosticKind::RecursionLimit, at);
            }
            return;
        }
        self.path.extend_from_slice(segments);
    }

    fn clear_path(&mut self) {
        self.path.clear();
        self.current = None;
        self.subpath_start = None;
    }

    fn paint(&mut self, at: Location, close: bool, stroke: bool, fill: Option<FillRule>) -> bool {
        if close && self.path.last().is_some_and(|s| *s != Segment::Close) {
            self.path.push(Segment::Close);
        }
        if !stroke && fill.is_none() && !self.pending_clip {
            self.clear_path();
            return true;
        }
        let ctm = self.gs.ctm;
        let t = |p: Point| ctm.apply(p);
        let segments: Vec<Segment> = self
            .path
            .iter()
            .map(|s| match *s {
                Segment::MoveTo(p) => Segment::MoveTo(t(p)),
                Segment::LineTo(p) => Segment::LineTo(t(p)),
                Segment::CurveTo(a, b, c) => Segment::CurveTo(t(a), t(b), t(c)),
                Segment::Close => Segment::Close,
            })
            .collect();
        // §8.5.4: the clip changes after painting, so this path is not clipped by its own W.
        let new_clip = if std::mem::take(&mut self.pending_clip) {
            bound(&segments)
        } else {
            None
        };
        if !segments.is_empty() && (stroke || fill.is_some()) {
            self.segments_left = self.segments_left.saturating_sub(segments.len());
            self.out.paths.push(Path {
                clip: self.gs.clip,
                segments,
                stroke,
                fill,
                line_width: self.gs.line_width,
                ctm,
                fill_color: self.gs.fill.clone(),
                stroke_color: self.gs.stroke.clone(),
                fill_alpha: self.gs.fill_alpha,
                stroke_alpha: self.gs.stroke_alpha,
                hidden: self.hidden > 0,
            });
        }
        if let Some(r) = new_clip {
            self.clip_to(r, at);
        }
        self.clear_path();
        true
    }

    /// Intersects `r` into the clip. A bound that is not finite or is inverted (from an
    /// overflowing CTM, where min/max skip NaN points) says nothing and is ignored, reported
    /// as `BadOperands` at `at`.
    pub(crate) fn clip_to(&mut self, r: Rect, at: Location) {
        if ![r.x0, r.y0, r.x1, r.y1].iter().all(|v| v.is_finite()) || r.x0 > r.x1 || r.y0 > r.y1 {
            self.diags.push(DiagnosticKind::BadOperands, at);
            return;
        }
        self.gs.clip = Some(match self.gs.clip {
            Some(c) => c.intersect(&r),
            None => r,
        });
    }

    fn ext_gstate(&mut self, key: &[u8], op: &Operation) {
        let Some(dict) = self.resource(b"ExtGState", key).and_then(Object::as_dict) else {
            self.bad(DiagnosticKind::MissingResource, op);
            return;
        };
        let file = self.file;
        let num = |k: &[u8]| {
            dict.get(k)
                .and_then(|o| file.deref(o).as_number())
                .filter(|n| n.is_finite())
        };
        if let Some(w) = num(b"LW") {
            self.gs.line_width = w;
        }
        if let Some(a) = num(b"ca") {
            self.gs.fill_alpha = a;
        }
        if let Some(a) = num(b"CA") {
            self.gs.stroke_alpha = a;
        }
        if let Some([font, size]) = dict
            .get(b"Font")
            .and_then(|f| file.deref(f).as_array())
            .and_then(|a| <&[Object; 2]>::try_from(a).ok())
            && let Some(size) = file.deref(size).as_number().filter(|s| s.is_finite())
        {
            self.set_font_ref(font, size, op.location);
        }
    }

    fn set_space(&mut self, key: &[u8], stroke: bool, op: &Operation) {
        let space = match device_space(key) {
            Some(s) => Some(s),
            None => match self.resource(b"ColorSpace", key) {
                Some(obj) => resolve_space(self.file, obj, op.location, &mut self.diags),
                None => None,
            },
        };
        match space {
            Some(s) => {
                let c = s.initial_color();
                self.put_color(s, c, stroke);
            }
            None => self.bad(DiagnosticKind::MissingResource, op),
        }
    }

    fn set_color(&mut self, args: &[Object], stroke: bool) -> bool {
        let space = if stroke {
            &self.gs.stroke_space
        } else {
            &self.gs.fill_space
        };
        match space.color(args) {
            Some(c) => {
                if stroke {
                    self.gs.stroke = c;
                } else {
                    self.gs.fill = c;
                }
                true
            }
            None => false,
        }
    }

    fn put_color(&mut self, space: Space, color: crate::model::Color, stroke: bool) {
        if stroke {
            self.gs.stroke_space = space;
            self.gs.stroke = color;
        } else {
            self.gs.fill_space = space;
            self.gs.fill = color;
        }
    }
}

/// Bound of every point of `segments`, curve control points included; `None` when empty.
/// pdfium's CPDF_StreamContentParser::AddPathObject likewise drops a clip with no points.
fn bound(segments: &[Segment]) -> Option<Rect> {
    let mut points = segments
        .iter()
        .flat_map(|s| match *s {
            Segment::MoveTo(p) | Segment::LineTo(p) => [Some(p), None, None],
            Segment::CurveTo(a, b, c) => [Some(a), Some(b), Some(c)],
            Segment::Close => [None, None, None],
        })
        .flatten();
    let first = points.next()?;
    let start = Rect::from_corners(first.x, first.y, first.x, first.y);
    Some(points.fold(start, |r, p| {
        r.union(&Rect::from_corners(p.x, p.y, p.x, p.y))
    }))
}
