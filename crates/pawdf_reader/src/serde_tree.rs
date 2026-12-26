//! The structure tree's serde form. A nested form would recurse once per level while decoding
//! untrusted bytes, so the tree travels as a pre-order list and is rebuilt with an explicit
//! stack, capped at the depth the reader itself reads.

use std::sync::Arc;

use pawdf_core::Diagnostic;
use serde::{Deserialize, Serialize};

use crate::document::MAX_TREE_DEPTH;
use crate::error::{Error, ErrorKind};
use crate::model::{MarkedContentRef, ObjectRef, StructElement, StructKid, StructTree};

#[derive(Serialize, Deserialize)]
pub(crate) struct FlatTree {
    elements: Vec<FlatElement>,
    roots: usize,
    diagnostics: Vec<Diagnostic>,
}

#[derive(Serialize, Deserialize)]
struct FlatElement {
    role: String,
    standard: String,
    title: Option<String>,
    alt: Option<String>,
    actual_text: Option<String>,
    lang: Option<String>,
    expansion: Option<String>,
    page: Option<usize>,
    row_span: u32,
    col_span: u32,
    kids: Vec<FlatKid>,
}

/// `Element` stands for the next element in the list.
#[derive(Serialize, Deserialize)]
enum FlatKid {
    Element,
    MarkedContent(MarkedContentRef),
    Object(ObjectRef),
}

impl From<StructTree> for FlatTree {
    fn from(tree: StructTree) -> Self {
        let mut elements = Vec::new();
        let mut stack: Vec<Arc<StructElement>> = tree.roots.iter().rev().cloned().collect();
        while let Some(e) = stack.pop() {
            let kids = e
                .children
                .iter()
                .map(|k| match k {
                    StructKid::Element(_) => FlatKid::Element,
                    StructKid::MarkedContent(m) => FlatKid::MarkedContent(m.clone()),
                    StructKid::Object(o) => FlatKid::Object(o.clone()),
                })
                .collect();
            elements.push(FlatElement {
                role: e.role.clone(),
                standard: e.standard.clone(),
                title: e.title.clone(),
                alt: e.alt.clone(),
                actual_text: e.actual_text.clone(),
                lang: e.lang.clone(),
                expansion: e.expansion.clone(),
                page: e.page,
                row_span: e.row_span,
                col_span: e.col_span,
                kids,
            });
            stack.extend(e.children.iter().rev().filter_map(|k| match k {
                StructKid::Element(c) => Some(Arc::clone(c)),
                _ => None,
            }));
        }
        FlatTree {
            elements,
            roots: tree.roots.len(),
            diagnostics: tree.diagnostics,
        }
    }
}

/// An element being rebuilt: its remaining flat kids and the kids built so far.
struct Frame {
    element: FlatElement,
    kids: std::vec::IntoIter<FlatKid>,
    built: Vec<StructKid>,
}

impl Frame {
    fn new(mut element: FlatElement) -> Self {
        let kids = std::mem::take(&mut element.kids).into_iter();
        Frame {
            element,
            kids,
            built: Vec::new(),
        }
    }

    fn finish(self) -> StructElement {
        let e = self.element;
        StructElement {
            role: e.role,
            standard: e.standard,
            title: e.title,
            alt: e.alt,
            actual_text: e.actual_text,
            lang: e.lang,
            expansion: e.expansion,
            page: e.page,
            row_span: e.row_span,
            col_span: e.col_span,
            children: self.built,
        }
    }
}

impl TryFrom<FlatTree> for StructTree {
    type Error = Error;

    fn try_from(flat: FlatTree) -> Result<Self, Error> {
        let bad = |reason| Error {
            kind: ErrorKind::InvalidContent { reason },
        };
        let malformed = || bad("malformed structure tree");
        let mut elements = flat.elements.into_iter();
        let mut roots = Vec::new();
        for _ in 0..flat.roots {
            let mut stack = vec![Frame::new(elements.next().ok_or_else(malformed)?)];
            while let Some(top) = stack.last_mut() {
                match top.kids.next() {
                    Some(FlatKid::MarkedContent(m)) => top.built.push(StructKid::MarkedContent(m)),
                    Some(FlatKid::Object(o)) => top.built.push(StructKid::Object(o)),
                    Some(FlatKid::Element) => {
                        if stack.len() >= MAX_TREE_DEPTH {
                            return Err(bad("structure tree deeper than 64"));
                        }
                        stack.push(Frame::new(elements.next().ok_or_else(malformed)?));
                    }
                    None => {
                        let done = stack.pop().ok_or_else(malformed)?.finish();
                        match stack.last_mut() {
                            Some(parent) => parent.built.push(StructKid::Element(Arc::new(done))),
                            None => roots.push(Arc::new(done)),
                        }
                    }
                }
            }
        }
        if elements.next().is_some() {
            return Err(malformed());
        }
        Ok(StructTree {
            roots,
            diagnostics: flat.diagnostics,
        })
    }
}
