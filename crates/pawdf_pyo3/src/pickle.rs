//! Pickling of result objects. Each pickles as `_unpickle(name, payload, extras)`: `payload` is a
//! version header and the postcard bytes of the Rust data the object still holds; `extras` are
//! child objects already built in Python, which pickle handles itself. Lists are never built just
//! to be pickled, and Rust data is never rebuilt from Python objects.

use std::sync::Arc;

use pyo3::exceptions::{PyTypeError, PyValueError};
use pyo3::types::{PyBytes, PyList, PyTuple, PyType};
use serde::Serialize;
use serde::de::DeserializeOwned;

use super::export::ExportPage;
use super::*;

const HEADER: &str = concat!("pawdf ", env!("CARGO_PKG_VERSION"));

pub(crate) type Reduced = (Py<PyAny>, (&'static str, Py<PyBytes>, Py<PyTuple>));

pub(crate) trait Pickle:
    pyo3::PyClass + Into<pyo3::PyClassInitializer<Self>> + Sized
{
    const CLASS: &'static str;
    const EXTRAS: usize = 0;
    fn state(&self, py: Python<'_>) -> PyResult<(Vec<u8>, Vec<Py<PyAny>>)>;
    fn restore(py: Python<'_>, payload: &[u8], x: &Extras<'_>) -> PyResult<Self>;
}

pub(crate) fn reduce<T: Pickle>(obj: &T, py: Python<'_>) -> PyResult<Reduced> {
    let (payload, extras) = obj.state(py)?;
    let head = HEADER.len() + 1;
    // `new_with` returns `MemoryError` where `new` panics, and writes in place: payloads can
    // hold whole images.
    let bytes = PyBytes::new_with(py, head + payload.len(), |out| {
        out[..HEADER.len()].copy_from_slice(HEADER.as_bytes());
        out[HEADER.len()] = 0;
        out[head..].copy_from_slice(&payload);
        Ok(())
    })?;
    let unpickle = py.import("pawdf._core")?.getattr("_unpickle")?.unbind();
    Ok((
        unpickle,
        (T::CLASS, bytes.unbind(), PyTuple::new(py, extras)?.unbind()),
    ))
}

pub(crate) fn refuse(what: &str) -> PyErr {
    PyTypeError::new_err(format!(
        "{what} cannot be pickled; pass the file path to the worker and open it there"
    ))
}

fn unpickling_error(py: Python<'_>, msg: String) -> PyErr {
    match py
        .import("pickle")
        .and_then(|m| m.getattr("UnpicklingError"))
        .and_then(|t| Ok(t.cast_into::<PyType>()?))
    {
        Ok(t) => PyErr::from_type(t, msg),
        Err(e) => e,
    }
}

fn corrupt(py: Python<'_>, name: &str) -> PyErr {
    unpickling_error(py, format!("corrupt pawdf {name} pickle"))
}

fn encode<T: Serialize + ?Sized>(value: &T) -> PyResult<Vec<u8>> {
    postcard::to_allocvec(value).map_err(|e| PyValueError::new_err(format!("cannot pickle: {e}")))
}

fn decode<T: DeserializeOwned>(py: Python<'_>, name: &str, bytes: &[u8]) -> PyResult<T> {
    match postcard::take_from_bytes::<T>(bytes) {
        Ok((value, [])) => Ok(value),
        _ => Err(corrupt(py, name)),
    }
}

/// The objects after the payload, checked for count and type as they are taken.
pub(crate) struct Extras<'py> {
    py: Python<'py>,
    name: &'static str,
    items: Bound<'py, PyTuple>,
}

impl<'py> Extras<'py> {
    fn get(&self, i: usize) -> PyResult<Bound<'py, PyAny>> {
        self.items.get_item(i)
    }

    fn list(&self, i: usize) -> PyResult<Py<PyList>> {
        Ok(self
            .get(i)?
            .cast_into::<PyList>()
            .map_err(|_| corrupt(self.py, self.name))?
            .unbind())
    }

    fn obj<T: pyo3::PyClass>(&self, i: usize) -> PyResult<Py<T>> {
        Ok(self
            .get(i)?
            .cast_into::<T>()
            .map_err(|_| corrupt(self.py, self.name))?
            .unbind())
    }

    fn opt<T: pyo3::PyClass>(&self, i: usize) -> PyResult<Option<Py<T>>> {
        if self.get(i)?.is_none() {
            Ok(None)
        } else {
            self.obj(i).map(Some)
        }
    }

    fn bytes(&self, i: usize) -> PyResult<Py<PyBytes>> {
        Ok(self
            .get(i)?
            .cast_into::<PyBytes>()
            .map_err(|_| corrupt(self.py, self.name))?
            .unbind())
    }
}

/// The source's postcard bytes while it is held, else the built object as an extra.
fn lazy_state<S: Serialize, O>(
    py: Python<'_>,
    lazy: &Lazy<S, O>,
    extra: impl FnOnce(&O) -> Py<PyAny>,
) -> PyResult<(Option<Vec<u8>>, Py<PyAny>)> {
    match lazy.snapshot(py, |s| encode(s))? {
        Ok(bytes) => Ok((Some(bytes?), py.None())),
        Err(built) => Ok((None, extra(built))),
    }
}

fn list_state<T: Serialize>(
    py: Python<'_>,
    l: &LazyList<T>,
) -> PyResult<(Option<Vec<u8>>, Py<PyAny>)> {
    lazy_state(py, &l.list, |o| o.clone_ref(py).into_any())
}

fn lazy_from<S: DeserializeOwned, O>(
    x: &Extras<'_>,
    blob: Option<Vec<u8>>,
    built: impl FnOnce() -> PyResult<O>,
) -> PyResult<Lazy<S, O>> {
    match blob {
        Some(b) => Ok(Lazy::new(decode(x.py, x.name, &b)?)),
        None => Ok(Lazy::built(x.py, built()?)),
    }
}

fn list_from<T: DeserializeOwned>(
    x: &Extras<'_>,
    blob: Option<Vec<u8>>,
    i: usize,
) -> PyResult<LazyList<T>> {
    match blob {
        Some(b) => Ok(LazyList::new(decode(x.py, x.name, &b)?)),
        None => {
            let list = x.list(i)?;
            Ok(LazyList {
                len: list.bind(x.py).len(),
                list: Lazy::built(x.py, list),
            })
        }
    }
}

macro_rules! whole {
    ($($t:ident),* $(,)?) => {$(
        impl Pickle for $t {
            const CLASS: &'static str = stringify!($t);
            fn state(&self, _py: Python<'_>) -> PyResult<(Vec<u8>, Vec<Py<PyAny>>)> {
                Ok((encode(&self.0)?, vec![]))
            }
            fn restore(py: Python<'_>, payload: &[u8], _x: &Extras<'_>) -> PyResult<Self> {
                Ok($t(decode(py, Self::CLASS, payload)?))
            }
        }
    )*};
}

whole!(
    Diagnostic,
    Color,
    FontInfo,
    Destination,
    MarkedContentRef,
    ObjectRef,
    Annotation,
    Widget,
    FormField,
    Permissions,
    Encryption,
);

/// A shared item pickles alone and comes back in a `PageContent` of its own.
macro_rules! shared {
    ($($t:ident => $field:ident),* $(,)?) => {$(
        impl Pickle for $t {
            const CLASS: &'static str = stringify!($t);
            fn state(&self, _py: Python<'_>) -> PyResult<(Vec<u8>, Vec<Py<PyAny>>)> {
                Ok((encode(&*self.0)?, vec![]))
            }
            fn restore(py: Python<'_>, payload: &[u8], _x: &Extras<'_>) -> PyResult<Self> {
                let content = r::PageContent {
                    $field: vec![decode(py, Self::CLASS, payload)?],
                    ..r::PageContent::default()
                };
                Ok($t(Shared {
                    content: Arc::new(content),
                    items: |c| &c.$field,
                    index: 0,
                }))
            }
        }
    )*};
}

shared!(Glyph => glyphs, Path => paths, MarkedContent => marked_contents);

/// Objects with a list of built children and diagnostics, and nothing else.
macro_rules! lists {
    ($($t:ident),* $(,)?) => {$(
        impl Pickle for $t {
            const CLASS: &'static str = stringify!($t);
            const EXTRAS: usize = 2;
            fn state(&self, py: Python<'_>) -> PyResult<(Vec<u8>, Vec<Py<PyAny>>)> {
                Ok((
                    vec![],
                    vec![self.items.clone_ref(py).into_any(), self.diagnostics.clone_ref(py).into_any()],
                ))
            }
            fn restore(_py: Python<'_>, _payload: &[u8], x: &Extras<'_>) -> PyResult<Self> {
                Ok($t { items: x.list(0)?, diagnostics: x.list(1)? })
            }
        }
    )*};
}

lists!(Outline, Annotations, FormFields);

impl Pickle for SoftMask {
    const CLASS: &'static str = "SoftMask";
    const EXTRAS: usize = 1;
    fn state(&self, py: Python<'_>) -> PyResult<(Vec<u8>, Vec<Py<PyAny>>)> {
        let (data, built) = lazy_state(py, &self.data, |b| b.clone_ref(py).into_any())?;
        Ok((encode(&(&self.mask, data))?, vec![built]))
    }
    fn restore(py: Python<'_>, payload: &[u8], x: &Extras<'_>) -> PyResult<Self> {
        let (mask, data): (r::SoftMask, _) = decode(py, Self::CLASS, payload)?;
        Ok(SoftMask {
            mask,
            data: lazy_from(x, data, || x.bytes(0))?,
        })
    }
}

impl Pickle for Image {
    const CLASS: &'static str = "Image";
    const EXTRAS: usize = 2;
    fn state(&self, py: Python<'_>) -> PyResult<(Vec<u8>, Vec<Py<PyAny>>)> {
        let (data, data_built) = lazy_state(py, &self.data, |b| b.clone_ref(py).into_any())?;
        let (smask, smask_built) = lazy_state(py, &self.smask, |m| match m {
            Some(m) => m.clone_ref(py).into_any(),
            None => py.None(),
        })?;
        Ok((
            encode(&(&self.image, data, smask))?,
            vec![data_built, smask_built],
        ))
    }
    fn restore(py: Python<'_>, payload: &[u8], x: &Extras<'_>) -> PyResult<Self> {
        let (image, data, smask): (r::Image, _, _) = decode(py, Self::CLASS, payload)?;
        Ok(Image {
            image,
            data: lazy_from(x, data, || x.bytes(0))?,
            smask: lazy_from(x, smask, || x.opt::<SoftMask>(1))?,
        })
    }
}

impl Pickle for PageContent {
    const CLASS: &'static str = "PageContent";
    const EXTRAS: usize = 2;
    fn state(&self, py: Python<'_>) -> PyResult<(Vec<u8>, Vec<Py<PyAny>>)> {
        let (images, images_built) = list_state(py, &self.images)?;
        let (fonts, fonts_built) = list_state(py, &self.fonts)?;
        Ok((
            encode(&(&self.geometry, &*self.data, images, fonts))?,
            vec![images_built, fonts_built],
        ))
    }
    fn restore(py: Python<'_>, payload: &[u8], x: &Extras<'_>) -> PyResult<Self> {
        let (geometry, data, images, fonts): (Geometry, r::PageContent, _, _) =
            decode(py, Self::CLASS, payload)?;
        let images: LazyList<r::Image> = list_from(x, images, 0)?;
        let fonts: LazyList<r::FontInfo> = list_from(x, fonts, 1)?;
        data.validate(images.len, fonts.len)
            .map_err(|e| unpickling_error(py, format!("corrupt pawdf PageContent pickle: {e}")))?;
        Ok(PageContent {
            geometry,
            glyphs: PyOnceLock::new(),
            paths: PyOnceLock::new(),
            images,
            fonts,
            marked_contents: PyOnceLock::new(),
            diagnostics: diagnostics(py, data.diagnostics.clone())?,
            data: Arc::new(data),
        })
    }
}

impl Pickle for OutlineItem {
    const CLASS: &'static str = "OutlineItem";
    const EXTRAS: usize = 2;
    fn state(&self, py: Python<'_>) -> PyResult<(Vec<u8>, Vec<Py<PyAny>>)> {
        let dest = self
            .dest
            .as_ref()
            .map_or_else(|| py.None(), |d| d.clone_ref(py).into_any());
        Ok((
            encode(&self.title)?,
            vec![dest, self.children.clone_ref(py).into_any()],
        ))
    }
    fn restore(py: Python<'_>, payload: &[u8], x: &Extras<'_>) -> PyResult<Self> {
        Ok(OutlineItem {
            title: decode(py, Self::CLASS, payload)?,
            dest: x.opt(0)?,
            children: x.list(1)?,
        })
    }
}

impl Pickle for StructElement {
    const CLASS: &'static str = "StructElement";
    fn state(&self, _py: Python<'_>) -> PyResult<(Vec<u8>, Vec<Py<PyAny>>)> {
        let tree = r::StructTree {
            roots: vec![Arc::clone(&self.element)],
            diagnostics: vec![],
        };
        Ok((encode(&tree)?, vec![]))
    }
    fn restore(py: Python<'_>, payload: &[u8], _x: &Extras<'_>) -> PyResult<Self> {
        let tree: r::StructTree = decode(py, Self::CLASS, payload)?;
        match tree.roots.as_slice() {
            [root] => Ok(StructElement::new(root)),
            _ => Err(corrupt(py, Self::CLASS)),
        }
    }
}

impl Pickle for StructTree {
    const CLASS: &'static str = "StructTree";
    fn state(&self, _py: Python<'_>) -> PyResult<(Vec<u8>, Vec<Py<PyAny>>)> {
        Ok((encode(&self.tree)?, vec![]))
    }
    fn restore(py: Python<'_>, payload: &[u8], _x: &Extras<'_>) -> PyResult<Self> {
        let tree: r::StructTree = decode(py, Self::CLASS, payload)?;
        Ok(StructTree {
            roots: PyOnceLock::new(),
            diagnostics: diagnostics(py, tree.diagnostics.clone())?,
            tree,
        })
    }
}

fn orientation_of(py: Python<'_>, name: &str, s: &str) -> PyResult<layout::Orientation> {
    match s {
        "horizontal" => Ok(layout::Orientation::Horizontal),
        "vertical" => Ok(layout::Orientation::Vertical),
        _ => Err(corrupt(py, name)),
    }
}

impl Pickle for Word {
    const CLASS: &'static str = "Word";
    fn state(&self, _py: Python<'_>) -> PyResult<(Vec<u8>, Vec<Py<PyAny>>)> {
        Ok((encode(&(self.bbox, &self.text, &self.glyphs))?, vec![]))
    }
    fn restore(py: Python<'_>, payload: &[u8], _x: &Extras<'_>) -> PyResult<Self> {
        let (bbox, text, glyphs) = decode(py, Self::CLASS, payload)?;
        Ok(Word { bbox, text, glyphs })
    }
}

impl Pickle for Line {
    const CLASS: &'static str = "Line";
    const EXTRAS: usize = 1;
    fn state(&self, py: Python<'_>) -> PyResult<(Vec<u8>, Vec<Py<PyAny>>)> {
        let o = orientation_of(py, Self::CLASS, self.orientation)?;
        let (words, built) = list_state(py, &self.words)?;
        Ok((
            encode(&(self.bbox, o, &self.text, words, &self.glyphs))?,
            vec![built],
        ))
    }
    fn restore(py: Python<'_>, payload: &[u8], x: &Extras<'_>) -> PyResult<Self> {
        let (bbox, o, text, words, glyphs): (_, layout::Orientation, _, _, _) =
            decode(py, Self::CLASS, payload)?;
        Ok(Line {
            bbox,
            orientation: orientation(o),
            text,
            words: list_from(x, words, 0)?,
            glyphs,
        })
    }
}

impl Pickle for Block {
    const CLASS: &'static str = "Block";
    const EXTRAS: usize = 1;
    fn state(&self, py: Python<'_>) -> PyResult<(Vec<u8>, Vec<Py<PyAny>>)> {
        let o = orientation_of(py, Self::CLASS, self.orientation)?;
        let (lines, built) = list_state(py, &self.lines)?;
        Ok((encode(&(self.bbox, o, &self.text, lines))?, vec![built]))
    }
    fn restore(py: Python<'_>, payload: &[u8], x: &Extras<'_>) -> PyResult<Self> {
        let (bbox, o, text, lines): (_, layout::Orientation, _, _) =
            decode(py, Self::CLASS, payload)?;
        Ok(Block {
            bbox,
            orientation: orientation(o),
            text,
            lines: list_from(x, lines, 0)?,
        })
    }
}

/// `Layout` and `Tables`: one lazy list plus diagnostics.
macro_rules! listed {
    ($($t:ident . $field:ident),* $(,)?) => {$(
        impl Pickle for $t {
            const CLASS: &'static str = stringify!($t);
            const EXTRAS: usize = 2;
            fn state(&self, py: Python<'_>) -> PyResult<(Vec<u8>, Vec<Py<PyAny>>)> {
                let (items, built) = list_state(py, &self.$field)?;
                Ok((encode(&items)?, vec![built, self.diagnostics.clone_ref(py).into_any()]))
            }
            fn restore(py: Python<'_>, payload: &[u8], x: &Extras<'_>) -> PyResult<Self> {
                let items = decode(py, Self::CLASS, payload)?;
                Ok($t { $field: list_from(x, items, 0)?, diagnostics: x.list(1)? })
            }
        }
    )*};
}

listed!(Layout.blocks, Tables.tables);

impl Pickle for Table {
    const CLASS: &'static str = "Table";
    const EXTRAS: usize = 1;
    fn state(&self, py: Python<'_>) -> PyResult<(Vec<u8>, Vec<Py<PyAny>>)> {
        let (cells, built) = list_state(py, &self.cells)?;
        Ok((
            encode(&(self.bbox, self.rows, self.cols, cells))?,
            vec![built],
        ))
    }
    fn restore(py: Python<'_>, payload: &[u8], x: &Extras<'_>) -> PyResult<Self> {
        let (bbox, rows, cols, cells) = decode(py, Self::CLASS, payload)?;
        Ok(Table {
            bbox,
            rows,
            cols,
            cells: list_from(x, cells, 0)?,
        })
    }
}

impl Pickle for Cell {
    const CLASS: &'static str = "Cell";
    const EXTRAS: usize = 1;
    fn state(&self, py: Python<'_>) -> PyResult<(Vec<u8>, Vec<Py<PyAny>>)> {
        let (l, built) = lazy_state(py, &self.layout, |o| o.clone_ref(py).into_any())?;
        let head = (
            self.row,
            self.col,
            self.row_span,
            self.col_span,
            self.header,
            self.bbox,
        );
        Ok((encode(&(head, l))?, vec![built]))
    }
    fn restore(py: Python<'_>, payload: &[u8], x: &Extras<'_>) -> PyResult<Self> {
        let ((row, col, row_span, col_span, header, bbox), l) = decode(py, Self::CLASS, payload)?;
        Ok(Cell {
            row,
            col,
            row_span,
            col_span,
            header,
            bbox,
            layout: lazy_from(x, l, || x.obj::<super::Layout>(0))?,
        })
    }
}

impl Pickle for ExportPage {
    const CLASS: &'static str = "ExportPage";
    const EXTRAS: usize = 1;
    fn state(&self, py: Python<'_>) -> PyResult<(Vec<u8>, Vec<Py<PyAny>>)> {
        Ok((
            encode(&(&self.text, self.path(), &self.continues, &self.removed))?,
            vec![self.diagnostics.clone_ref(py).into_any()],
        ))
    }
    fn restore(py: Python<'_>, payload: &[u8], x: &Extras<'_>) -> PyResult<Self> {
        let (text, path, continues, removed): (_, Vec<(u8, String)>, _, _) =
            decode(py, Self::CLASS, payload)?;
        Ok(ExportPage {
            text,
            path: path.into_iter().map(|(l, s)| (l, s.into())).collect(),
            continues,
            removed,
            diagnostics: x.list(0)?,
        })
    }
}

/// Rebuilds an object pickled by [`reduce`]. Private: only pickle calls it.
#[pyfunction]
pub(crate) fn _unpickle(
    py: Python<'_>,
    name: &str,
    payload: &[u8],
    extras: Bound<'_, PyTuple>,
) -> PyResult<Py<PyAny>> {
    let Some(at) = payload.iter().position(|&b| b == 0) else {
        return Err(corrupt(py, name));
    };
    let (head, body) = (&payload[..at], &payload[at + 1..]);
    if head != HEADER.as_bytes() {
        return Err(match head.strip_prefix(b"pawdf ") {
            Some(v) => unpickling_error(
                py,
                format!(
                    "pickled by pawdf {}, cannot load in pawdf {}",
                    String::from_utf8_lossy(v),
                    env!("CARGO_PKG_VERSION")
                ),
            ),
            None => corrupt(py, name),
        });
    }

    fn build<T: Pickle>(
        py: Python<'_>,
        body: &[u8],
        extras: Bound<'_, PyTuple>,
    ) -> PyResult<Py<PyAny>> {
        if extras.len() != T::EXTRAS {
            return Err(corrupt(py, T::CLASS));
        }
        let x = Extras {
            py,
            name: T::CLASS,
            items: extras,
        };
        Ok(Py::new(py, T::restore(py, body, &x)?)?.into_any())
    }

    macro_rules! dispatch {
        ($($t:ident),* $(,)?) => {
            $(if name == <$t as Pickle>::CLASS { return build::<$t>(py, body, extras); })*
        };
    }
    dispatch!(
        Diagnostic,
        Color,
        FontInfo,
        Glyph,
        Path,
        SoftMask,
        Image,
        PageContent,
        MarkedContent,
        Destination,
        OutlineItem,
        Outline,
        StructElement,
        MarkedContentRef,
        ObjectRef,
        StructTree,
        Annotation,
        Annotations,
        Widget,
        FormField,
        FormFields,
        Word,
        Line,
        Block,
        Layout,
        Table,
        Cell,
        Tables,
        ExportPage,
        Permissions,
        Encryption,
    );
    Err(unpickling_error(
        py,
        format!("unknown pawdf class {name:?}"),
    ))
}
