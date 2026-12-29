use std::ops::Deref;
use std::sync::{Arc, Mutex, PoisonError};

use pyo3::create_exception;
use pyo3::exceptions::{
    PyException, PyIndexError, PyOverflowError, PyRuntimeError, PyTypeError, PyValueError,
};
use pyo3::prelude::*;
use pyo3::sync::PyOnceLock;
use pyo3::types::{PyBytes, PyList, PyRange, PyTuple};

use pawdf_layout as layout;
use pawdf_reader as r;
use r::{Diagnostic as CoreDiagnostic, Location};

mod export;
mod pickle;

create_exception!(
    pawdf._core,
    PdfError,
    PyException,
    "The PDF could not be read."
);
create_exception!(
    pawdf._core,
    EncryptedError,
    PdfError,
    "The PDF is encrypted and could not be decrypted."
);
create_exception!(
    pawdf._core,
    PasswordError,
    EncryptedError,
    "No password (given or empty) opened the encrypted PDF."
);
create_exception!(
    pawdf._core,
    UnsupportedEncryptionError,
    EncryptedError,
    "The PDF uses an unsupported security handler or encryption method."
);

type Rect4 = (f64, f64, f64, f64);
type Matrix6 = (f64, f64, f64, f64, f64, f64);

fn rect(r: r::Rect) -> Rect4 {
    (r.x0, r.y0, r.x1, r.y1)
}

fn matrix(m: r::Matrix) -> Matrix6 {
    (m.a, m.b, m.c, m.d, m.e, m.f)
}

fn to_py_err(e: r::Error) -> PyErr {
    match e.kind {
        r::ErrorKind::Core(c) if matches!(c.kind, r::CoreErrorKind::IncorrectPassword { .. }) => {
            PasswordError::new_err(c.to_string())
        }
        r::ErrorKind::Core(c) if matches!(c.kind, r::CoreErrorKind::UnsupportedEncryption(_)) => {
            UnsupportedEncryptionError::new_err(c.to_string())
        }
        r::ErrorKind::PageOutOfRange { .. } => PyIndexError::new_err(e.to_string()),
        r::ErrorKind::InvalidContent { .. } => PyValueError::new_err(e.to_string()),
        r::ErrorKind::Core(_) => PdfError::new_err(e.to_string()),
    }
}

fn wmode(w: r::WritingMode) -> &'static str {
    match w {
        r::WritingMode::Horizontal => "horizontal",
        r::WritingMode::Vertical => "vertical",
    }
}

fn family(f: r::ColorSpaceFamily) -> &'static str {
    match f {
        r::ColorSpaceFamily::CalGray => "cal_gray",
        r::ColorSpaceFamily::CalRgb => "cal_rgb",
        r::ColorSpaceFamily::Lab => "lab",
        r::ColorSpaceFamily::Separation => "separation",
        r::ColorSpaceFamily::DeviceN => "device_n",
        r::ColorSpaceFamily::Indexed => "indexed",
        r::ColorSpaceFamily::Unknown => "unknown",
    }
}

fn space_name(s: &r::ColorSpace) -> &'static str {
    match s {
        r::ColorSpace::Gray => "gray",
        r::ColorSpace::Rgb => "rgb",
        r::ColorSpace::Cmyk => "cmyk",
        r::ColorSpace::Indexed { .. } => "indexed",
        r::ColorSpace::Other { family: f, .. } => family(*f),
    }
}

fn image_kind(d: &r::ImageData) -> &'static str {
    match d {
        r::ImageData::Samples(_) => "samples",
        r::ImageData::Jpeg(_) => "jpeg",
        r::ImageData::Jpx(_) => "jpx",
        r::ImageData::Jbig2 { .. } => "jbig2",
        r::ImageData::Ccitt { .. } => "ccitt",
        r::ImageData::Unknown(_) => "unknown",
    }
}

fn take_image_bytes(d: &mut r::ImageData) -> Vec<u8> {
    match d {
        r::ImageData::Samples(b)
        | r::ImageData::Jpeg(b)
        | r::ImageData::Jpx(b)
        | r::ImageData::Jbig2 { data: b, .. }
        | r::ImageData::Ccitt { data: b, .. }
        | r::ImageData::Unknown(b) => std::mem::take(b),
    }
}

/// A recovery from malformed input.
#[pyclass(frozen, module = "pawdf._core")]
struct Diagnostic(CoreDiagnostic);

#[pymethods]
impl Diagnostic {
    fn __reduce__(&self, py: Python<'_>) -> PyResult<pickle::Reduced> {
        pickle::reduce(self, py)
    }

    #[getter]
    fn kind(&self) -> &'static str {
        self.0.kind.name()
    }

    #[getter]
    fn offset(&self) -> u64 {
        match self.0.location {
            Location::File(o) | Location::Stream { offset: o, .. } => o,
            Location::Object(_) => 0,
        }
    }

    #[getter]
    fn object(&self) -> Option<(u32, u16)> {
        match self.0.location {
            Location::Stream { obj, .. } | Location::Object(obj) => Some((obj.num, obj.generation)),
            Location::File(_) => None,
        }
    }

    fn __repr__(&self) -> String {
        format!(
            "Diagnostic(kind='{}', offset={}, object={})",
            self.kind(),
            self.offset(),
            match self.object() {
                Some((n, g)) => format!("({n}, {g})"),
                None => "None".to_owned(),
            }
        )
    }
}

fn diagnostics(py: Python<'_>, d: Vec<CoreDiagnostic>) -> PyResult<Py<PyList>> {
    let items = d
        .into_iter()
        .map(|x| Py::new(py, Diagnostic(x)))
        .collect::<PyResult<Vec<_>>>()?;
    Ok(PyList::new(py, items)?.unbind())
}

/// A color in its own color space.
#[pyclass(frozen, module = "pawdf._core")]
struct Color(r::Color);

#[pymethods]
impl Color {
    fn __reduce__(&self, py: Python<'_>) -> PyResult<pickle::Reduced> {
        pickle::reduce(self, py)
    }

    #[getter]
    fn family(&self) -> &'static str {
        match &self.0 {
            r::Color::Gray(_) => "gray",
            r::Color::Rgb(_) => "rgb",
            r::Color::Cmyk(_) => "cmyk",
            r::Color::Pattern(_) => "pattern",
            r::Color::Other { family: f, .. } => family(*f),
        }
    }

    #[getter]
    fn components<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyTuple>> {
        let c: Vec<f64> = match &self.0 {
            r::Color::Gray(g) => vec![f64::from(*g)],
            r::Color::Rgb(c) => c.iter().map(|&v| f64::from(v)).collect(),
            r::Color::Cmyk(c) => c.iter().map(|&v| f64::from(v)).collect(),
            r::Color::Other { components, .. } => {
                components.iter().map(|&v| f64::from(v)).collect()
            }
            r::Color::Pattern(_) => Vec::new(),
        };
        PyTuple::new(py, c)
    }

    #[getter]
    fn pattern(&self) -> Option<&str> {
        match &self.0 {
            r::Color::Pattern(p) => Some(p),
            _ => None,
        }
    }

    fn __repr__(&self, py: Python<'_>) -> PyResult<String> {
        Ok(format!(
            "Color(family={:?}, components={})",
            self.family(),
            self.components(py)?.repr()?
        ))
    }
}

/// A font as seen from one page.
#[pyclass(frozen, module = "pawdf._core")]
struct FontInfo(r::FontInfo);

#[pymethods]
impl FontInfo {
    fn __reduce__(&self, py: Python<'_>) -> PyResult<pickle::Reduced> {
        pickle::reduce(self, py)
    }

    #[getter]
    fn base_font(&self) -> &str {
        &self.0.base_font
    }

    #[getter]
    fn kind(&self) -> &'static str {
        match self.0.kind {
            r::FontKind::Type1 => "type1",
            r::FontKind::MmType1 => "mmtype1",
            r::FontKind::TrueType => "truetype",
            r::FontKind::Type3 => "type3",
            r::FontKind::Type0 => "type0",
        }
    }

    #[getter]
    fn embedded(&self) -> bool {
        self.0.embedded
    }

    #[getter]
    fn wmode(&self) -> &'static str {
        wmode(self.0.wmode)
    }

    fn __repr__(&self) -> String {
        format!(
            "FontInfo(base_font={:?}, kind={:?}, embedded={})",
            self.0.base_font,
            self.kind(),
            if self.0.embedded { "True" } else { "False" }
        )
    }
}

/// One glyph, path or marked-content sequence, read in place from the content it shares with its `PageContent`, so
/// handing it to Python copies nothing.
struct Shared<T> {
    content: Arc<r::PageContent>,
    items: fn(&r::PageContent) -> &[T],
    index: usize,
}

impl<T> Deref for Shared<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &(self.items)(&self.content)[self.index]
    }
}

/// Builds outside the cell's lock: allocating can run the garbage collector, and a hook reading
/// the same attribute would deadlock on that lock. The first list stored wins.
fn cached_list(
    py: Python<'_>,
    cell: &PyOnceLock<Py<PyList>>,
    build: impl FnOnce() -> PyResult<Py<PyList>>,
) -> PyResult<Py<PyList>> {
    if let Some(list) = cell.get(py) {
        return Ok(list.clone_ref(py));
    }
    let built = build()?;
    Ok(match cell.set(py, built.clone_ref(py)) {
        Ok(()) => built,
        Err(_) => cell.get(py).map_or(built, |list| list.clone_ref(py)),
    })
}

fn shared_list<T, W: pyo3::PyClass + Into<pyo3::PyClassInitializer<W>>>(
    py: Python<'_>,
    cell: &PyOnceLock<Py<PyList>>,
    content: &Arc<r::PageContent>,
    items: fn(&r::PageContent) -> &[T],
    wrap: fn(Shared<T>) -> W,
) -> PyResult<Py<PyList>> {
    cached_list(py, cell, || {
        let objs = (0..items(content).len())
            .map(|index| {
                let content = Arc::clone(content);
                Py::new(
                    py,
                    wrap(Shared {
                        content,
                        items,
                        index,
                    }),
                )
            })
            .collect::<PyResult<Vec<_>>>()?;
        Ok(PyList::new(py, objs)?.unbind())
    })
}

/// A Python object built from Rust data on first access. The data is moved into it, not kept
/// alongside.
struct Lazy<S, O> {
    source: Mutex<Option<S>>,
    built: PyOnceLock<O>,
}

impl<S, O> Lazy<S, O> {
    fn new(source: S) -> Self {
        Lazy {
            source: Mutex::new(Some(source)),
            built: PyOnceLock::new(),
        }
    }

    fn get(&self, py: Python<'_>, build: impl FnOnce(S) -> PyResult<O>) -> PyResult<&O> {
        self.built.get_or_try_init(py, || {
            let source = self
                .source
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take();
            // Only an earlier failed build leaves neither the data nor the object.
            build(source.ok_or_else(|| PyRuntimeError::new_err("lost after an earlier error"))?)
        })
    }

    /// Already built, as when unpickled with its object.
    fn built(py: Python<'_>, built: O) -> Self {
        let lazy = Lazy {
            source: Mutex::new(None),
            built: PyOnceLock::new(),
        };
        let _ = lazy.built.set(py, built);
        lazy
    }

    /// `encode` applied to the source while it is still held, else the built object. A build in
    /// progress on another thread is waited for, so one of the two is always there.
    fn snapshot<E>(&self, py: Python<'_>, encode: impl FnOnce(&S) -> E) -> PyResult<Result<E, &O>> {
        // `encode` runs under the lock, so it must not touch Python objects.
        if let Some(source) = self
            .source
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
        {
            return Ok(Ok(encode(source)));
        }
        self.built
            .get_or_try_init(py, || {
                Err(PyRuntimeError::new_err("lost after an earlier error"))
            })
            .map(Err)
    }
}

/// A child list built on first access, with its length known before.
struct LazyList<T> {
    len: usize,
    list: Lazy<Vec<T>, Py<PyList>>,
}

impl<T> LazyList<T> {
    fn new(items: Vec<T>) -> Self {
        LazyList {
            len: items.len(),
            list: Lazy::new(items),
        }
    }

    fn get<W: pyo3::PyClass + Into<pyo3::PyClassInitializer<W>>>(
        &self,
        py: Python<'_>,
        wrap: fn(T) -> W,
    ) -> PyResult<Py<PyList>> {
        let built = self.list.get(py, |items| list(py, items, wrap))?;
        Ok(built.clone_ref(py))
    }
}

/// One shown character code.
#[pyclass(frozen, module = "pawdf._core")]
struct Glyph(Shared<r::Glyph>);

#[pymethods]
impl Glyph {
    fn __reduce__(&self, py: Python<'_>) -> PyResult<pickle::Reduced> {
        pickle::reduce(self, py)
    }

    #[getter]
    fn text(&self) -> &str {
        &self.0.text
    }

    #[getter]
    fn code(&self) -> u32 {
        self.0.code
    }

    #[getter]
    fn font(&self) -> usize {
        self.0.font
    }

    #[getter]
    fn size(&self) -> f64 {
        self.0.size
    }

    #[getter]
    fn matrix(&self) -> Matrix6 {
        matrix(self.0.matrix)
    }

    #[getter]
    fn origin(&self) -> (f64, f64) {
        (self.0.origin.x, self.0.origin.y)
    }

    #[getter]
    fn advance(&self) -> f64 {
        self.0.advance
    }

    #[getter]
    fn bbox(&self) -> Rect4 {
        rect(self.0.bbox)
    }

    #[getter]
    fn wmode(&self) -> &'static str {
        wmode(self.0.wmode)
    }

    #[getter]
    fn render_mode(&self) -> u8 {
        self.0.render_mode as u8
    }

    #[getter]
    fn fill(&self) -> Color {
        Color(self.0.fill.clone())
    }

    #[getter]
    fn stroke(&self) -> Color {
        Color(self.0.stroke.clone())
    }

    #[getter]
    fn fill_alpha(&self) -> f64 {
        self.0.fill_alpha
    }

    #[getter]
    fn stroke_alpha(&self) -> f64 {
        self.0.stroke_alpha
    }

    #[getter]
    fn clip(&self) -> Option<Rect4> {
        self.0.clip.map(rect)
    }

    #[getter]
    fn hidden(&self) -> bool {
        self.0.hidden
    }

    fn __repr__(&self) -> String {
        format!(
            "Glyph(text={:?}, origin={:?}, font={})",
            self.0.text,
            self.origin(),
            self.0.font
        )
    }
}

/// A painted path.
#[pyclass(frozen, module = "pawdf._core")]
struct Path(Shared<r::Path>);

#[pymethods]
impl Path {
    fn __reduce__(&self, py: Python<'_>) -> PyResult<pickle::Reduced> {
        pickle::reduce(self, py)
    }

    #[getter]
    fn segments<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyList>> {
        let items = self
            .0
            .segments
            .iter()
            .map(|s| {
                let (op, pts): (&str, Vec<f64>) = match *s {
                    r::Segment::MoveTo(p) => ("m", vec![p.x, p.y]),
                    r::Segment::LineTo(p) => ("l", vec![p.x, p.y]),
                    r::Segment::CurveTo(a, b, c) => ("c", vec![a.x, a.y, b.x, b.y, c.x, c.y]),
                    r::Segment::Close => ("h", Vec::new()),
                };
                (op, PyTuple::new(py, pts)?).into_pyobject(py)
            })
            .collect::<PyResult<Vec<_>>>()?;
        PyList::new(py, items)
    }

    #[getter]
    fn stroke(&self) -> bool {
        self.0.stroke
    }

    #[getter]
    fn fill(&self) -> Option<&'static str> {
        self.0.fill.map(|f| match f {
            r::FillRule::NonZero => "nonzero",
            r::FillRule::EvenOdd => "evenodd",
        })
    }

    #[getter]
    fn line_width(&self) -> f64 {
        self.0.line_width
    }

    #[getter]
    fn ctm(&self) -> Matrix6 {
        matrix(self.0.ctm)
    }

    #[getter]
    fn fill_color(&self) -> Color {
        Color(self.0.fill_color.clone())
    }

    #[getter]
    fn stroke_color(&self) -> Color {
        Color(self.0.stroke_color.clone())
    }

    #[getter]
    fn fill_alpha(&self) -> f64 {
        self.0.fill_alpha
    }

    #[getter]
    fn stroke_alpha(&self) -> f64 {
        self.0.stroke_alpha
    }

    #[getter]
    fn clip(&self) -> Option<Rect4> {
        self.0.clip.map(rect)
    }

    #[getter]
    fn hidden(&self) -> bool {
        self.0.hidden
    }

    fn __repr__(&self) -> String {
        format!(
            "Path(segments={}, stroke={}, fill={:?})",
            self.0.segments.len(),
            if self.0.stroke { "True" } else { "False" },
            self.fill()
        )
    }
}

fn decode_tuple<'py>(
    py: Python<'py>,
    d: &Option<Vec<f32>>,
) -> PyResult<Option<Bound<'py, PyTuple>>> {
    d.as_ref()
        .map(|d| PyTuple::new(py, d.iter().map(|&v| f64::from(v))))
        .transpose()
}

/// Moves the image bytes to Python once.
fn moved_bytes(py: Python<'_>, cell: &Lazy<Vec<u8>, Py<PyBytes>>) -> PyResult<Py<PyBytes>> {
    let built = cell.get(py, |bytes| {
        // `new_with` returns `MemoryError` where `new` panics.
        let copy = PyBytes::new_with(py, bytes.len(), |out| {
            out.copy_from_slice(&bytes);
            Ok(())
        })?;
        Ok(copy.unbind())
    })?;
    Ok(built.clone_ref(py))
}

/// A soft mask (`/SMask`) image.
#[pyclass(frozen, module = "pawdf._core")]
struct SoftMask {
    /// Its bytes are moved into `data`; the variant stays for `kind`.
    mask: r::SoftMask,
    data: Lazy<Vec<u8>, Py<PyBytes>>,
}

impl SoftMask {
    fn new(mut mask: r::SoftMask) -> Self {
        SoftMask {
            data: Lazy::new(take_image_bytes(&mut mask.data)),
            mask,
        }
    }
}

#[pymethods]
impl SoftMask {
    fn __reduce__(&self, py: Python<'_>) -> PyResult<pickle::Reduced> {
        pickle::reduce(self, py)
    }

    #[getter]
    fn width(&self) -> u32 {
        self.mask.width
    }

    #[getter]
    fn height(&self) -> u32 {
        self.mask.height
    }

    #[getter]
    fn bpc(&self) -> u8 {
        self.mask.bpc
    }

    #[getter]
    fn decode<'py>(&self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyTuple>>> {
        decode_tuple(py, &self.mask.decode)
    }

    #[getter]
    fn kind(&self) -> &'static str {
        image_kind(&self.mask.data)
    }

    #[getter]
    fn data(&self, py: Python<'_>) -> PyResult<Py<PyBytes>> {
        moved_bytes(py, &self.data)
    }

    fn __repr__(&self) -> String {
        format!(
            "SoftMask(width={}, height={}, kind={:?})",
            self.mask.width,
            self.mask.height,
            self.kind()
        )
    }
}

/// A placed image.
#[pyclass(frozen, module = "pawdf._core")]
struct Image {
    /// Its `smask` and data bytes are moved into the fields below.
    image: r::Image,
    data: Lazy<Vec<u8>, Py<PyBytes>>,
    smask: Lazy<Option<r::SoftMask>, Option<Py<SoftMask>>>,
}

impl Image {
    fn new(mut image: r::Image) -> Self {
        Image {
            smask: Lazy::new(image.smask.take()),
            data: Lazy::new(take_image_bytes(&mut image.data)),
            image,
        }
    }
}

#[pymethods]
impl Image {
    fn __reduce__(&self, py: Python<'_>) -> PyResult<pickle::Reduced> {
        pickle::reduce(self, py)
    }

    #[getter]
    fn name(&self) -> Option<&str> {
        self.image.name.as_deref()
    }

    #[getter]
    fn inline(&self) -> bool {
        self.image.inline
    }

    #[getter]
    fn ctm(&self) -> Matrix6 {
        matrix(self.image.ctm)
    }

    #[getter]
    fn bbox(&self) -> Rect4 {
        rect(self.image.bbox)
    }

    #[getter]
    fn width(&self) -> u32 {
        self.image.width
    }

    #[getter]
    fn height(&self) -> u32 {
        self.image.height
    }

    #[getter]
    fn bpc(&self) -> u8 {
        self.image.bpc
    }

    #[getter]
    fn color_space(&self) -> Option<&'static str> {
        self.image.color_space.as_ref().map(space_name)
    }

    #[getter]
    fn indexed<'py>(&self, py: Python<'py>) -> Option<(&'static str, u8, Bound<'py, PyBytes>)> {
        match &self.image.color_space {
            Some(r::ColorSpace::Indexed {
                base,
                hival,
                lookup,
            }) => Some((space_name(base), *hival, PyBytes::new(py, lookup))),
            _ => None,
        }
    }

    #[getter]
    fn image_mask(&self) -> bool {
        self.image.image_mask
    }

    #[getter]
    fn decode<'py>(&self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyTuple>>> {
        decode_tuple(py, &self.image.decode)
    }

    #[getter]
    fn kind(&self) -> &'static str {
        image_kind(&self.image.data)
    }

    #[getter]
    fn data(&self, py: Python<'_>) -> PyResult<Py<PyBytes>> {
        moved_bytes(py, &self.data)
    }

    #[getter]
    fn jbig2_globals<'py>(&self, py: Python<'py>) -> Option<Bound<'py, PyBytes>> {
        match &self.image.data {
            r::ImageData::Jbig2 {
                globals: Some(g), ..
            } => Some(PyBytes::new(py, g)),
            _ => None,
        }
    }

    #[getter]
    fn ccitt<'py>(&self, py: Python<'py>) -> PyResult<Option<Bound<'py, pyo3::types::PyDict>>> {
        let r::ImageData::Ccitt { params: p, .. } = &self.image.data else {
            return Ok(None);
        };
        let d = pyo3::types::PyDict::new(py);
        d.set_item("k", p.k)?;
        d.set_item("columns", p.columns)?;
        d.set_item("rows", p.rows)?;
        d.set_item("black_is_1", p.black_is_1)?;
        d.set_item("encoded_byte_align", p.encoded_byte_align)?;
        d.set_item("end_of_line", p.end_of_line)?;
        d.set_item("end_of_block", p.end_of_block)?;
        Ok(Some(d))
    }

    #[getter]
    fn smask(&self, py: Python<'_>) -> PyResult<Option<Py<SoftMask>>> {
        let built = self.smask.get(py, |mask| {
            mask.map(|mask| Py::new(py, SoftMask::new(mask)))
                .transpose()
        })?;
        Ok(built.as_ref().map(|m| m.clone_ref(py)))
    }

    #[getter]
    fn clip(&self) -> Option<Rect4> {
        self.image.clip.map(rect)
    }

    #[getter]
    fn hidden(&self) -> bool {
        self.image.hidden
    }

    fn __repr__(&self) -> String {
        format!(
            "Image(name={:?}, width={}, height={}, kind={:?})",
            self.image.name,
            self.image.width,
            self.image.height,
            self.kind()
        )
    }
}

/// Everything extracted from one page, in content-stream order.
#[pyclass(frozen, module = "pawdf._core")]
struct PageContent {
    /// For the layout functions: the page's geometry and its content without `images` and `fonts`, which they do not read. Not the
    /// `r::Page`, which would keep the whole document alive.
    geometry: Geometry,
    data: Arc<r::PageContent>,
    glyphs: PyOnceLock<Py<PyList>>,
    paths: PyOnceLock<Py<PyList>>,
    images: LazyList<r::Image>,
    fonts: LazyList<r::FontInfo>,
    marked_contents: PyOnceLock<Py<PyList>>,
    #[pyo3(get)]
    diagnostics: Py<PyList>,
}

/// One marked-content sequence and the content it covers.
#[pyclass(frozen, module = "pawdf._core")]
struct MarkedContent(Shared<r::MarkedContent>);

fn range<'py>(py: Python<'py>, r: &std::ops::Range<usize>) -> PyResult<Bound<'py, PyRange>> {
    let n = |v: usize| isize::try_from(v).unwrap_or(isize::MAX);
    PyRange::new(py, n(r.start), n(r.end))
}

#[pymethods]
impl MarkedContent {
    fn __reduce__(&self, py: Python<'_>) -> PyResult<pickle::Reduced> {
        pickle::reduce(self, py)
    }

    #[getter]
    fn tag(&self) -> &str {
        &self.0.tag
    }

    #[getter]
    fn mcid(&self) -> Option<u32> {
        self.0.mcid
    }

    #[getter]
    fn stream(&self) -> Option<(u32, u16)> {
        self.0.stream.map(|r| (r.num, r.generation))
    }

    #[getter]
    fn actual_text(&self) -> Option<&str> {
        self.0.actual_text.as_deref()
    }

    #[getter]
    fn artifact_type(&self) -> Option<&str> {
        self.0.artifact_type.as_deref()
    }

    #[getter]
    fn artifact_subtype(&self) -> Option<&str> {
        self.0.artifact_subtype.as_deref()
    }

    #[getter]
    fn glyphs<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyRange>> {
        range(py, &self.0.glyphs)
    }

    #[getter]
    fn paths<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyRange>> {
        range(py, &self.0.paths)
    }

    #[getter]
    fn images<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyRange>> {
        range(py, &self.0.images)
    }

    fn __repr__(&self) -> String {
        format!(
            "MarkedContent(tag={:?}, mcid={:?}, glyphs=range({}, {}))",
            self.0.tag, self.0.mcid, self.0.glyphs.start, self.0.glyphs.end
        )
    }
}

fn list<T, W: pyo3::PyClass + Into<pyo3::PyClassInitializer<W>>>(
    py: Python<'_>,
    items: Vec<T>,
    wrap: fn(T) -> W,
) -> PyResult<Py<PyList>> {
    let objs = items
        .into_iter()
        .map(|x| Py::new(py, wrap(x)))
        .collect::<PyResult<Vec<_>>>()?;
    Ok(PyList::new(py, objs)?.unbind())
}

#[pymethods]
impl PageContent {
    fn __reduce__(&self, py: Python<'_>) -> PyResult<pickle::Reduced> {
        pickle::reduce(self, py)
    }

    #[getter]
    fn glyphs(&self, py: Python<'_>) -> PyResult<Py<PyList>> {
        shared_list(py, &self.glyphs, &self.data, |c| &c.glyphs, Glyph)
    }

    #[getter]
    fn paths(&self, py: Python<'_>) -> PyResult<Py<PyList>> {
        shared_list(py, &self.paths, &self.data, |c| &c.paths, Path)
    }

    #[getter]
    fn images(&self, py: Python<'_>) -> PyResult<Py<PyList>> {
        self.images.get(py, Image::new)
    }

    #[getter]
    fn fonts(&self, py: Python<'_>) -> PyResult<Py<PyList>> {
        self.fonts.get(py, FontInfo)
    }

    #[getter]
    fn marked_contents(&self, py: Python<'_>) -> PyResult<Py<PyList>> {
        shared_list(
            py,
            &self.marked_contents,
            &self.data,
            |c| &c.marked_contents,
            MarkedContent,
        )
    }

    fn __repr__(&self, py: Python<'_>) -> String {
        format!(
            "PageContent(glyphs={}, paths={}, images={}, fonts={}, marked_contents={}, diagnostics={})",
            self.data.glyphs.len(),
            self.data.paths.len(),
            self.images.len,
            self.fonts.len,
            self.data.marked_contents.len(),
            self.diagnostics.bind(py).len()
        )
    }
}

/// A position in this document.
#[pyclass(frozen, module = "pawdf._core")]
struct Destination(r::Destination);

fn opt_float(v: Option<f64>) -> String {
    v.map_or("None".to_owned(), |v| format!("{v:?}"))
}

#[pymethods]
impl Destination {
    fn __reduce__(&self, py: Python<'_>) -> PyResult<pickle::Reduced> {
        pickle::reduce(self, py)
    }

    #[getter]
    fn page(&self) -> usize {
        self.0.page
    }

    #[getter]
    fn left(&self) -> Option<f64> {
        self.0.left
    }

    #[getter]
    fn top(&self) -> Option<f64> {
        self.0.top
    }

    fn __repr__(&self) -> String {
        format!(
            "Destination(page={}, left={}, top={})",
            self.0.page,
            opt_float(self.0.left),
            opt_float(self.0.top)
        )
    }
}

/// One outline item.
#[pyclass(frozen, module = "pawdf._core")]
struct OutlineItem {
    #[pyo3(get)]
    title: String,
    #[pyo3(get)]
    dest: Option<Py<Destination>>,
    #[pyo3(get)]
    children: Py<PyList>,
}

/// Recurses once per nesting level, which the reader caps.
fn outline_items(py: Python<'_>, items: Vec<r::OutlineItem>) -> PyResult<Py<PyList>> {
    let objs = items
        .into_iter()
        .map(|i| {
            Py::new(
                py,
                OutlineItem {
                    title: i.title,
                    dest: i.dest.map(|d| Py::new(py, Destination(d))).transpose()?,
                    children: outline_items(py, i.children)?,
                },
            )
        })
        .collect::<PyResult<Vec<_>>>()?;
    Ok(PyList::new(py, objs)?.unbind())
}

#[pymethods]
impl OutlineItem {
    fn __reduce__(&self, py: Python<'_>) -> PyResult<pickle::Reduced> {
        pickle::reduce(self, py)
    }

    fn __repr__(&self, py: Python<'_>) -> PyResult<String> {
        Ok(format!(
            "OutlineItem(title={}, dest={}, children={})",
            self.title.clone().into_pyobject(py)?.repr()?,
            match &self.dest {
                Some(d) => d.get().__repr__(),
                None => "None".to_owned(),
            },
            self.children.bind(py).len()
        ))
    }
}

/// The document outline (bookmarks).
#[pyclass(frozen, module = "pawdf._core")]
struct Outline {
    #[pyo3(get)]
    items: Py<PyList>,
    #[pyo3(get)]
    diagnostics: Py<PyList>,
}

#[pymethods]
impl Outline {
    fn __reduce__(&self, py: Python<'_>) -> PyResult<pickle::Reduced> {
        pickle::reduce(self, py)
    }

    fn __repr__(&self, py: Python<'_>) -> String {
        format!(
            "Outline(items={}, diagnostics={})",
            self.items.bind(py).len(),
            self.diagnostics.bind(py).len()
        )
    }
}

/// One structure element of a tagged PDF.
#[pyclass(frozen, module = "pawdf._core")]
struct StructElement {
    element: Arc<r::StructElement>,
    children: PyOnceLock<Py<PyList>>,
}

impl StructElement {
    fn new(element: &Arc<r::StructElement>) -> Self {
        StructElement {
            element: Arc::clone(element),
            children: PyOnceLock::new(),
        }
    }
}

fn opt_usize(v: Option<usize>) -> String {
    v.map_or("None".to_owned(), |v| v.to_string())
}

#[pymethods]
impl StructElement {
    fn __reduce__(&self, py: Python<'_>) -> PyResult<pickle::Reduced> {
        pickle::reduce(self, py)
    }

    #[getter]
    fn role(&self) -> &str {
        &self.element.role
    }

    #[getter]
    fn standard(&self) -> &str {
        &self.element.standard
    }

    #[getter]
    fn title(&self) -> Option<&str> {
        self.element.title.as_deref()
    }

    #[getter]
    fn alt(&self) -> Option<&str> {
        self.element.alt.as_deref()
    }

    #[getter]
    fn actual_text(&self) -> Option<&str> {
        self.element.actual_text.as_deref()
    }

    #[getter]
    fn lang(&self) -> Option<&str> {
        self.element.lang.as_deref()
    }

    #[getter]
    fn expansion(&self) -> Option<&str> {
        self.element.expansion.as_deref()
    }

    #[getter]
    fn page(&self) -> Option<usize> {
        self.element.page
    }

    #[getter]
    fn row_span(&self) -> u32 {
        self.element.row_span
    }

    #[getter]
    fn col_span(&self) -> u32 {
        self.element.col_span
    }

    #[getter]
    fn children(&self, py: Python<'_>) -> PyResult<Py<PyList>> {
        cached_list(py, &self.children, || {
            let kids = self
                .element
                .children
                .iter()
                .map(|k| match k {
                    r::StructKid::Element(e) => Ok(Py::new(py, StructElement::new(e))?.into_any()),
                    r::StructKid::MarkedContent(m) => {
                        Ok(Py::new(py, MarkedContentRef(m.clone()))?.into_any())
                    }
                    r::StructKid::Object(o) => Ok(Py::new(py, ObjectRef(o.clone()))?.into_any()),
                })
                .collect::<PyResult<Vec<_>>>()?;
            Ok(PyList::new(py, kids)?.unbind())
        })
    }

    fn __repr__(&self, py: Python<'_>) -> PyResult<String> {
        Ok(format!(
            "StructElement(role={}, standard={}, page={}, children={})",
            self.role().into_pyobject(py)?.repr()?,
            self.standard().into_pyobject(py)?.repr()?,
            opt_usize(self.element.page),
            self.element.children.len()
        ))
    }
}

/// A marked-content sequence of a structure element.
#[pyclass(frozen, module = "pawdf._core")]
struct MarkedContentRef(r::MarkedContentRef);

#[pymethods]
impl MarkedContentRef {
    fn __reduce__(&self, py: Python<'_>) -> PyResult<pickle::Reduced> {
        pickle::reduce(self, py)
    }

    #[getter]
    fn page(&self) -> Option<usize> {
        self.0.page
    }

    #[getter]
    fn mcid(&self) -> u32 {
        self.0.mcid
    }

    #[getter]
    fn stream(&self) -> Option<(u32, u16)> {
        self.0.stream.map(|r| (r.num, r.generation))
    }

    fn __repr__(&self) -> String {
        let stream = self
            .stream()
            .map_or("None".to_owned(), |(n, g)| format!("({n}, {g})"));
        format!(
            "MarkedContentRef(page={}, mcid={}, stream={stream})",
            opt_usize(self.0.page),
            self.0.mcid
        )
    }
}

/// A PDF object of a structure element.
#[pyclass(frozen, module = "pawdf._core")]
struct ObjectRef(r::ObjectRef);

#[pymethods]
impl ObjectRef {
    fn __reduce__(&self, py: Python<'_>) -> PyResult<pickle::Reduced> {
        pickle::reduce(self, py)
    }

    #[getter]
    fn object(&self) -> (u32, u16) {
        (self.0.object.num, self.0.object.generation)
    }

    #[getter]
    fn page(&self) -> Option<usize> {
        self.0.page
    }

    #[getter]
    fn annotation(&self) -> Option<usize> {
        self.0.annotation
    }

    fn __repr__(&self) -> String {
        let (n, g) = self.object();
        format!(
            "ObjectRef(object=({n}, {g}), page={}, annotation={})",
            opt_usize(self.0.page),
            opt_usize(self.0.annotation)
        )
    }
}

/// The logical structure tree of a tagged PDF.
#[pyclass(frozen, module = "pawdf._core")]
struct StructTree {
    tree: r::StructTree,
    roots: PyOnceLock<Py<PyList>>,
    #[pyo3(get)]
    diagnostics: Py<PyList>,
}

#[pymethods]
impl StructTree {
    fn __reduce__(&self, py: Python<'_>) -> PyResult<pickle::Reduced> {
        pickle::reduce(self, py)
    }

    #[getter]
    fn roots(&self, py: Python<'_>) -> PyResult<Py<PyList>> {
        cached_list(py, &self.roots, || {
            let roots = self
                .tree
                .roots
                .iter()
                .map(|e| Py::new(py, StructElement::new(e)))
                .collect::<PyResult<Vec<_>>>()?;
            Ok(PyList::new(py, roots)?.unbind())
        })
    }

    fn __repr__(&self, py: Python<'_>) -> String {
        format!(
            "StructTree(roots={}, diagnostics={})",
            self.tree.roots.len(),
            self.diagnostics.bind(py).len()
        )
    }
}

/// One annotation. Its appearance is not read.
#[pyclass(frozen, module = "pawdf._core")]
struct Annotation(r::Annotation);

type Point2 = (f64, f64);
type Quad = (Point2, Point2, Point2, Point2);

#[pymethods]
impl Annotation {
    fn __reduce__(&self, py: Python<'_>) -> PyResult<pickle::Reduced> {
        pickle::reduce(self, py)
    }

    #[getter]
    fn subtype(&self) -> &str {
        &self.0.subtype
    }

    #[getter]
    fn rect(&self) -> Rect4 {
        rect(self.0.rect)
    }

    #[getter]
    fn contents(&self) -> Option<&str> {
        self.0.contents.as_deref()
    }

    #[getter]
    fn author(&self) -> Option<&str> {
        self.0.author.as_deref()
    }

    #[getter]
    fn name(&self) -> Option<&str> {
        self.0.name.as_deref()
    }

    #[getter]
    fn flags(&self) -> u32 {
        self.0.flags
    }

    #[getter]
    fn quad_points(&self) -> Vec<Quad> {
        self.0
            .quad_points
            .iter()
            .map(|q| {
                let [a, b, c, d] = q.map(|p| (p.x, p.y));
                (a, b, c, d)
            })
            .collect()
    }

    #[getter]
    fn dest(&self) -> Option<Destination> {
        self.0.dest.clone().map(Destination)
    }

    #[getter]
    fn uri(&self) -> Option<&str> {
        self.0.uri.as_deref()
    }

    #[getter]
    fn hidden(&self) -> bool {
        self.0.hidden
    }

    fn __repr__(&self, py: Python<'_>) -> PyResult<String> {
        Ok(format!(
            "Annotation(subtype={}, rect={:?})",
            self.subtype().into_pyobject(py)?.repr()?,
            self.rect()
        ))
    }
}

/// The annotations of one page.
#[pyclass(frozen, module = "pawdf._core")]
struct Annotations {
    #[pyo3(get)]
    items: Py<PyList>,
    #[pyo3(get)]
    diagnostics: Py<PyList>,
}

#[pymethods]
impl Annotations {
    fn __reduce__(&self, py: Python<'_>) -> PyResult<pickle::Reduced> {
        pickle::reduce(self, py)
    }

    fn __repr__(&self, py: Python<'_>) -> String {
        format!(
            "Annotations(items={}, diagnostics={})",
            self.items.bind(py).len(),
            self.diagnostics.bind(py).len()
        )
    }
}

/// One widget annotation of a form field.
#[pyclass(frozen, module = "pawdf._core")]
struct Widget(r::Widget);

#[pymethods]
impl Widget {
    fn __reduce__(&self, py: Python<'_>) -> PyResult<pickle::Reduced> {
        pickle::reduce(self, py)
    }

    #[getter]
    fn page(&self) -> Option<usize> {
        self.0.page
    }

    #[getter]
    fn rect(&self) -> Rect4 {
        rect(self.0.rect)
    }

    fn __repr__(&self) -> String {
        let page = self.0.page.map_or("None".to_owned(), |p| p.to_string());
        format!("Widget(page={page}, rect={:?})", self.rect())
    }
}

/// One terminal form field. Its appearance is not read.
#[pyclass(frozen, module = "pawdf._core")]
struct FormField(r::FormField);

#[pymethods]
impl FormField {
    fn __reduce__(&self, py: Python<'_>) -> PyResult<pickle::Reduced> {
        pickle::reduce(self, py)
    }

    #[getter]
    fn name(&self) -> &str {
        &self.0.name
    }

    #[getter]
    fn label(&self) -> Option<&str> {
        self.0.label.as_deref()
    }

    #[getter]
    fn kind(&self) -> &'static str {
        match self.0.kind {
            r::FieldKind::Text => "text",
            r::FieldKind::CheckBox => "checkbox",
            r::FieldKind::RadioButton => "radio",
            r::FieldKind::PushButton => "push_button",
            r::FieldKind::ComboBox => "combo_box",
            r::FieldKind::ListBox => "list_box",
            r::FieldKind::Signature => "signature",
            r::FieldKind::Unknown => "unknown",
        }
    }

    #[getter]
    fn values(&self) -> Vec<String> {
        self.0.values.clone()
    }

    #[getter]
    fn flags(&self) -> u32 {
        self.0.flags
    }

    #[getter]
    fn widgets(&self) -> Vec<Widget> {
        self.0.widgets.iter().cloned().map(Widget).collect()
    }

    fn __repr__(&self, py: Python<'_>) -> PyResult<String> {
        Ok(format!(
            "FormField(name={}, kind={}, values={})",
            self.name().into_pyobject(py)?.repr()?,
            self.kind().into_pyobject(py)?.repr()?,
            self.values().into_pyobject(py)?.repr()?
        ))
    }
}

/// The form fields of a document.
#[pyclass(frozen, module = "pawdf._core")]
struct FormFields {
    #[pyo3(get)]
    items: Py<PyList>,
    #[pyo3(get)]
    diagnostics: Py<PyList>,
}

#[pymethods]
impl FormFields {
    fn __reduce__(&self, py: Python<'_>) -> PyResult<pickle::Reduced> {
        pickle::reduce(self, py)
    }

    fn __repr__(&self, py: Python<'_>) -> String {
        format!(
            "FormFields(items={}, diagnostics={})",
            self.items.bind(py).len(),
            self.diagnostics.bind(py).len()
        )
    }
}

fn orientation(o: layout::Orientation) -> &'static str {
    match o {
        layout::Orientation::Horizontal => "horizontal",
        layout::Orientation::Vertical => "vertical",
    }
}

/// A run of glyphs between spaces.
#[pyclass(frozen, module = "pawdf._core")]
struct Word {
    #[pyo3(get)]
    bbox: Rect4,
    #[pyo3(get)]
    text: String,
    #[pyo3(get)]
    glyphs: Vec<usize>,
}

#[pymethods]
impl Word {
    fn __reduce__(&self, py: Python<'_>) -> PyResult<pickle::Reduced> {
        pickle::reduce(self, py)
    }

    fn __repr__(&self) -> String {
        format!("Word(text={:?}, bbox={:?})", self.text, self.bbox)
    }
}

/// One line of text.
#[pyclass(frozen, module = "pawdf._core")]
struct Line {
    #[pyo3(get)]
    bbox: Rect4,
    #[pyo3(get)]
    orientation: &'static str,
    #[pyo3(get)]
    text: String,
    words: LazyList<layout::Word>,
    #[pyo3(get)]
    glyphs: Vec<usize>,
}

#[pymethods]
impl Line {
    fn __reduce__(&self, py: Python<'_>) -> PyResult<pickle::Reduced> {
        pickle::reduce(self, py)
    }

    #[getter]
    fn words(&self, py: Python<'_>) -> PyResult<Py<PyList>> {
        self.words.get(py, word)
    }

    fn __repr__(&self) -> String {
        format!("Line(text={:?}, bbox={:?})", self.text, self.bbox)
    }
}

/// A group of neighbouring lines.
#[pyclass(frozen, module = "pawdf._core")]
struct Block {
    #[pyo3(get)]
    bbox: Rect4,
    #[pyo3(get)]
    orientation: &'static str,
    #[pyo3(get)]
    text: String,
    lines: LazyList<layout::Line>,
}

#[pymethods]
impl Block {
    fn __reduce__(&self, py: Python<'_>) -> PyResult<pickle::Reduced> {
        pickle::reduce(self, py)
    }

    #[getter]
    fn lines(&self, py: Python<'_>) -> PyResult<Py<PyList>> {
        self.lines.get(py, line)
    }

    fn __repr__(&self) -> String {
        format!(
            "Block(lines={}, bbox={:?}, text={:?})",
            self.lines.len, self.bbox, self.text
        )
    }
}

/// The blocks of one page, in reading order.
#[pyclass(frozen, module = "pawdf._core")]
struct Layout {
    blocks: LazyList<layout::Block>,
    #[pyo3(get)]
    diagnostics: Py<PyList>,
}

#[pymethods]
impl Layout {
    fn __reduce__(&self, py: Python<'_>) -> PyResult<pickle::Reduced> {
        pickle::reduce(self, py)
    }

    #[getter]
    fn blocks(&self, py: Python<'_>) -> PyResult<Py<PyList>> {
        self.blocks.get(py, block)
    }

    fn __repr__(&self, py: Python<'_>) -> String {
        format!(
            "Layout(blocks={}, diagnostics={})",
            self.blocks.len,
            self.diagnostics.bind(py).len()
        )
    }
}

fn word(w: layout::Word) -> Word {
    Word {
        bbox: rect(w.bbox),
        text: w.text,
        glyphs: w.glyphs,
    }
}

fn line(l: layout::Line) -> Line {
    Line {
        bbox: rect(l.bbox),
        orientation: orientation(l.orientation),
        text: l.text,
        words: LazyList::new(l.words),
        glyphs: l.glyphs,
    }
}

fn block(b: layout::Block) -> Block {
    Block {
        bbox: rect(b.bbox),
        orientation: orientation(b.orientation),
        text: b.text,
        lines: LazyList::new(b.lines),
    }
}

/// The page's reading diagnostics as Python objects, built once and shared by every layout
/// of the page.
fn shared_diagnostics(py: Python<'_>, read: Vec<r::Diagnostic>) -> PyResult<Vec<Py<Diagnostic>>> {
    read.into_iter()
        .map(|d| Py::new(py, Diagnostic(d)))
        .collect()
}

fn layout_result(py: Python<'_>, read: &[Py<Diagnostic>], l: layout::Layout) -> PyResult<Layout> {
    let mut diags: Vec<_> = read.iter().map(|d| d.clone_ref(py)).collect();
    for d in l.diagnostics {
        diags.push(Py::new(py, Diagnostic(d))?);
    }
    Ok(Layout {
        blocks: LazyList::new(l.blocks),
        diagnostics: PyList::new(py, diags)?.unbind(),
    })
}

/// What layout analysis needs from a page besides its content.
#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
struct Geometry {
    index: usize,
    media_box: r::Rect,
    rotate: r::Rotation,
    display_matrix: r::Matrix,
}

impl Geometry {
    fn of(page: &r::Page) -> Self {
        Geometry {
            index: page.index(),
            media_box: page.media_box(),
            rotate: page.rotate(),
            display_matrix: page.display_matrix(),
        }
    }
}

/// The first argument of the layout functions.
enum Source<'py> {
    Page(Bound<'py, Page>),
    Content(Bound<'py, PageContent>),
}

impl<'py> FromPyObject<'_, 'py> for Source<'py> {
    type Error = PyErr;

    fn extract(obj: Borrowed<'_, 'py, PyAny>) -> PyResult<Self> {
        if let Ok(page) = obj.cast::<Page>() {
            Ok(Source::Page(page.to_owned()))
        } else if let Ok(content) = obj.cast::<PageContent>() {
            Ok(Source::Content(content.to_owned()))
        } else {
            Err(PyTypeError::new_err(format!(
                "expected Page or PageContent, not {}",
                obj.get_type().name()?
            )))
        }
    }
}

impl Source<'_> {
    /// Runs `f` on the page's geometry and content with the GIL released, returning the reading
    /// diagnostics with its result. A `Page` is read here, without images.
    fn read<T: Send>(
        &self,
        py: Python<'_>,
        f: impl Send + FnOnce(&Geometry, &r::PageContent) -> T,
    ) -> (Vec<r::Diagnostic>, T) {
        match self {
            Source::Page(page) => {
                let p = &page.get().0;
                py.detach(|| {
                    let content = p.content_with(&r::ContentOptions { images: false });
                    let out = f(&Geometry::of(p), &content);
                    (content.diagnostics, out)
                })
            }
            Source::Content(content) => {
                let c = content.get();
                py.detach(|| (c.data.diagnostics.clone(), f(&c.geometry, &c.data)))
            }
        }
    }
}

/// Groups a page's glyphs into blocks, lines and words with pdfminer.six's algorithm.
/// Releases the GIL while reading and analyzing.
#[pyfunction]
#[pyo3(signature = (page, *, line_overlap=0.5, char_margin=2.0, line_margin=0.5, word_margin=0.1, boxes_flow=Some(0.5), detect_vertical=false))]
#[allow(clippy::too_many_arguments)]
fn layout_pdfminer(
    py: Python<'_>,
    page: Source<'_>,
    line_overlap: f64,
    char_margin: f64,
    line_margin: f64,
    word_margin: f64,
    boxes_flow: Option<f64>,
    detect_vertical: bool,
) -> PyResult<Layout> {
    let params = layout::pdfminer::Params {
        line_overlap,
        char_margin,
        line_margin,
        word_margin,
        boxes_flow,
        detect_vertical,
        rejoin: false,
    };
    let (read, result) = page.read(py, |p, content| {
        layout::pdfminer::analyze(content, p.media_box, p.rotate, &params)
    });
    let l = result.map_err(|e| PyValueError::new_err(e.to_string()))?;
    layout_result(py, &shared_diagnostics(py, read)?, l)
}

/// Groups the glyphs in each display-space region on their own, with pdfminer.six's
/// algorithm. Releases the GIL while reading and analyzing.
#[pyfunction]
#[pyo3(signature = (page, regions, *, line_overlap=0.5, char_margin=2.0, line_margin=0.5, word_margin=0.1, boxes_flow=Some(0.5), detect_vertical=false))]
#[allow(clippy::too_many_arguments)]
fn layout_text_in_regions(
    py: Python<'_>,
    page: Source<'_>,
    regions: Vec<Rect4>,
    line_overlap: f64,
    char_margin: f64,
    line_margin: f64,
    word_margin: f64,
    boxes_flow: Option<f64>,
    detect_vertical: bool,
) -> PyResult<Vec<Layout>> {
    let params = layout::pdfminer::Params {
        line_overlap,
        char_margin,
        line_margin,
        word_margin,
        boxes_flow,
        detect_vertical,
        rejoin: false,
    };
    let regions: Vec<_> = regions
        .into_iter()
        .map(|(x0, y0, x1, y1)| r::Rect { x0, y0, x1, y1 })
        .collect();
    let (read, result) = page.read(py, |p, content| {
        layout::pdfminer::analyze_regions(
            content,
            p.media_box,
            p.rotate,
            &p.display_matrix,
            &regions,
            &params,
        )
    });
    let layouts = result.map_err(|e| PyValueError::new_err(e.to_string()))?;
    let read = shared_diagnostics(py, read)?;
    layouts
        .into_iter()
        .map(|l| layout_result(py, &read, l))
        .collect()
}

/// A table on one page.
#[pyclass(frozen, module = "pawdf._core")]
struct Table {
    #[pyo3(get)]
    bbox: Rect4,
    #[pyo3(get)]
    rows: usize,
    #[pyo3(get)]
    cols: usize,
    cells: LazyList<layout::table::Cell>,
}

#[pymethods]
impl Table {
    fn __reduce__(&self, py: Python<'_>) -> PyResult<pickle::Reduced> {
        pickle::reduce(self, py)
    }

    #[getter]
    fn cells(&self, py: Python<'_>) -> PyResult<Py<PyList>> {
        self.cells.get(py, cell)
    }

    fn __repr__(&self) -> String {
        format!(
            "Table(rows={}, cols={}, cells={})",
            self.rows, self.cols, self.cells.len
        )
    }
}

/// One table cell.
#[pyclass(frozen, module = "pawdf._core")]
struct Cell {
    #[pyo3(get)]
    row: usize,
    #[pyo3(get)]
    col: usize,
    #[pyo3(get)]
    row_span: usize,
    #[pyo3(get)]
    col_span: usize,
    #[pyo3(get)]
    header: bool,
    #[pyo3(get)]
    bbox: Option<Rect4>,
    layout: Lazy<layout::Layout, Py<Layout>>,
}

#[pymethods]
impl Cell {
    fn __reduce__(&self, py: Python<'_>) -> PyResult<pickle::Reduced> {
        pickle::reduce(self, py)
    }

    #[getter]
    fn layout(&self, py: Python<'_>) -> PyResult<Py<Layout>> {
        let built = self
            .layout
            .get(py, |l| Py::new(py, layout_result(py, &[], l)?))?;
        Ok(built.clone_ref(py))
    }

    fn __repr__(&self) -> String {
        format!(
            "Cell(row={}, col={}, row_span={}, col_span={}, header={})",
            self.row,
            self.col,
            self.row_span,
            self.col_span,
            if self.header { "True" } else { "False" }
        )
    }
}

/// The tables found on one page.
#[pyclass(frozen, module = "pawdf._core")]
struct Tables {
    tables: LazyList<layout::table::Table>,
    #[pyo3(get)]
    diagnostics: Py<PyList>,
}

#[pymethods]
impl Tables {
    fn __reduce__(&self, py: Python<'_>) -> PyResult<pickle::Reduced> {
        pickle::reduce(self, py)
    }

    #[getter]
    fn tables(&self, py: Python<'_>) -> PyResult<Py<PyList>> {
        self.tables.get(py, table)
    }

    fn __repr__(&self, py: Python<'_>) -> String {
        format!(
            "Tables(tables={}, diagnostics={})",
            self.tables.len,
            self.diagnostics.bind(py).len()
        )
    }
}

fn cell(c: layout::table::Cell) -> Cell {
    Cell {
        row: c.row,
        col: c.col,
        row_span: c.row_span,
        col_span: c.col_span,
        header: c.header,
        bbox: c.bbox.map(rect),
        layout: Lazy::new(c.layout),
    }
}

fn table(t: layout::table::Table) -> Table {
    Table {
        bbox: rect(t.bbox),
        rows: t.rows,
        cols: t.cols,
        cells: LazyList::new(t.cells),
    }
}

/// `read` comes first in the diagnostics, then those of table detection.
fn tables_result(
    py: Python<'_>,
    mut read: Vec<r::Diagnostic>,
    t: layout::table::Tables,
) -> PyResult<Tables> {
    read.extend(t.diagnostics);
    Ok(Tables {
        tables: LazyList::new(t.tables),
        diagnostics: diagnostics(py, read)?,
    })
}

/// The tables of a page in a tagged PDF, from the structure tree. Releases the GIL while
/// reading and analyzing.
#[pyfunction]
#[pyo3(signature = (page, tree, region=None, *, line_overlap=0.5, char_margin=2.0, line_margin=0.5, word_margin=0.1, boxes_flow=Some(0.5), detect_vertical=false))]
#[allow(clippy::too_many_arguments)]
fn layout_tables_tagged(
    py: Python<'_>,
    page: Source<'_>,
    tree: &Bound<'_, StructTree>,
    region: Option<Rect4>,
    line_overlap: f64,
    char_margin: f64,
    line_margin: f64,
    word_margin: f64,
    boxes_flow: Option<f64>,
    detect_vertical: bool,
) -> PyResult<Tables> {
    let params = layout::pdfminer::Params {
        line_overlap,
        char_margin,
        line_margin,
        word_margin,
        boxes_flow,
        detect_vertical,
        rejoin: false,
    };
    let region = region.map(|(x0, y0, x1, y1)| r::Rect { x0, y0, x1, y1 });
    let tree = &tree.get().tree;
    let (mut read, result) = page.read(py, |p, content| {
        layout::table::tagged(
            content,
            tree,
            p.index,
            p.media_box,
            p.rotate,
            &p.display_matrix,
            region,
            &params,
        )
    });
    let t = result.map_err(|e| PyValueError::new_err(e.to_string()))?;
    read.extend_from_slice(&tree.diagnostics);
    tables_result(py, read, t)
}

/// The tables drawn with ruling lines on a page. Releases the GIL while reading and analyzing.
#[pyfunction]
#[pyo3(signature = (page, region=None, *, snap_tolerance=3.0, join_tolerance=3.0, edge_min_length=3.0, intersection_tolerance=3.0, line_overlap=0.5, char_margin=2.0, line_margin=0.5, word_margin=0.1, boxes_flow=Some(0.5), detect_vertical=false))]
#[allow(clippy::too_many_arguments)]
fn layout_tables_ruled(
    py: Python<'_>,
    page: Source<'_>,
    region: Option<Rect4>,
    snap_tolerance: f64,
    join_tolerance: f64,
    edge_min_length: f64,
    intersection_tolerance: f64,
    line_overlap: f64,
    char_margin: f64,
    line_margin: f64,
    word_margin: f64,
    boxes_flow: Option<f64>,
    detect_vertical: bool,
) -> PyResult<Tables> {
    let params = layout::pdfminer::Params {
        line_overlap,
        char_margin,
        line_margin,
        word_margin,
        boxes_flow,
        detect_vertical,
        rejoin: false,
    };
    let ruling = layout::table::RuledParams {
        snap_tolerance,
        join_tolerance,
        edge_min_length,
        intersection_tolerance,
    };
    let region = region.map(|(x0, y0, x1, y1)| r::Rect { x0, y0, x1, y1 });
    let (read, result) = page.read(py, |p, content| {
        layout::table::ruled(
            content,
            p.media_box,
            p.rotate,
            &p.display_matrix,
            region,
            &ruling,
            &params,
        )
    });
    let t = result.map_err(|e| PyValueError::new_err(e.to_string()))?;
    tables_result(py, read, t)
}

/// The table laid out by a page's text alone. Releases the GIL while reading and analyzing.
#[pyfunction]
#[pyo3(signature = (page, region=None, *, min_words_vertical=3, min_words_horizontal=1, line_overlap=0.5, char_margin=2.0, line_margin=0.5, word_margin=0.1, boxes_flow=Some(0.5), detect_vertical=false))]
#[allow(clippy::too_many_arguments)]
fn layout_tables_borderless(
    py: Python<'_>,
    page: Source<'_>,
    region: Option<Rect4>,
    min_words_vertical: usize,
    min_words_horizontal: usize,
    line_overlap: f64,
    char_margin: f64,
    line_margin: f64,
    word_margin: f64,
    boxes_flow: Option<f64>,
    detect_vertical: bool,
) -> PyResult<Tables> {
    let params = layout::pdfminer::Params {
        line_overlap,
        char_margin,
        line_margin,
        word_margin,
        boxes_flow,
        detect_vertical,
        rejoin: false,
    };
    let align = layout::table::BorderlessParams {
        min_words_vertical,
        min_words_horizontal,
    };
    let region = region.map(|(x0, y0, x1, y1)| r::Rect { x0, y0, x1, y1 });
    let (read, result) = page.read(py, |p, content| {
        layout::table::borderless(
            content,
            p.media_box,
            p.rotate,
            &p.display_matrix,
            region,
            &align,
            &params,
        )
    });
    let t = result.map_err(|e| PyValueError::new_err(e.to_string()))?;
    tables_result(py, read, t)
}

/// One page of a document.
#[pyclass(frozen, module = "pawdf._core")]
struct Page(r::Page);

#[pymethods]
impl Page {
    fn __reduce__(&self) -> PyResult<()> {
        Err(pickle::refuse("Page"))
    }

    #[getter]
    fn index(&self) -> usize {
        self.0.index()
    }

    #[getter]
    fn media_box(&self) -> Rect4 {
        rect(self.0.media_box())
    }

    #[getter]
    fn crop_box(&self) -> Rect4 {
        rect(self.0.crop_box())
    }

    #[getter]
    fn rotate(&self) -> u16 {
        self.0.rotate().degrees()
    }

    #[getter]
    fn display_matrix(&self) -> Matrix6 {
        matrix(self.0.display_matrix())
    }

    /// Extracts glyphs, painted paths, and images. Releases the GIL while parsing.
    fn content(&self, py: Python<'_>) -> PyResult<PageContent> {
        let (images, fonts, data) = py.detach(|| {
            let mut c = self.0.content();
            (
                std::mem::take(&mut c.images),
                std::mem::take(&mut c.fonts),
                c,
            )
        });
        let data = Arc::new(data);
        Ok(PageContent {
            geometry: Geometry::of(&self.0),
            glyphs: PyOnceLock::new(),
            paths: PyOnceLock::new(),
            images: LazyList::new(images),
            fonts: LazyList::new(fonts),
            marked_contents: PyOnceLock::new(),
            diagnostics: diagnostics(py, data.diagnostics.clone())?,
            data,
        })
    }

    /// The page's annotations, read on every call. Releases the GIL while parsing.
    fn annotations(&self, py: Python<'_>) -> PyResult<Annotations> {
        let a = py.detach(|| self.0.annotations());
        Ok(Annotations {
            items: list(py, a.items, Annotation)?,
            diagnostics: diagnostics(py, a.diagnostics)?,
        })
    }

    fn __repr__(&self) -> String {
        format!(
            "Page(index={}, media_box={:?}, rotate={})",
            self.index(),
            self.media_box(),
            self.rotate()
        )
    }
}

/// The permission flags `/P` of an encrypted PDF. Reported, not enforced.
#[pyclass(frozen, module = "pawdf._core")]
struct Permissions(r::Permissions);

#[pymethods]
impl Permissions {
    fn __reduce__(&self, py: Python<'_>) -> PyResult<pickle::Reduced> {
        pickle::reduce(self, py)
    }

    #[getter]
    fn bits(&self) -> u32 {
        self.0.bits()
    }

    #[getter]
    fn print(&self) -> bool {
        self.0.print()
    }

    #[getter]
    fn modify(&self) -> bool {
        self.0.modify()
    }

    #[getter]
    fn copy(&self) -> bool {
        self.0.copy()
    }

    #[getter]
    fn annotate(&self) -> bool {
        self.0.annotate()
    }

    #[getter]
    fn fill_forms(&self) -> bool {
        self.0.fill_forms()
    }

    #[getter]
    fn extract_for_accessibility(&self) -> bool {
        self.0.extract_for_accessibility()
    }

    #[getter]
    fn assemble(&self) -> bool {
        self.0.assemble()
    }

    #[getter]
    fn print_high_quality(&self) -> bool {
        self.0.print_high_quality()
    }

    fn __repr__(&self) -> String {
        format!("Permissions(bits={:#010x})", self.0.bits())
    }
}

/// How an encrypted PDF was opened.
#[pyclass(frozen, module = "pawdf._core")]
struct Encryption(r::Encryption);

#[pymethods]
impl Encryption {
    fn __reduce__(&self, py: Python<'_>) -> PyResult<pickle::Reduced> {
        pickle::reduce(self, py)
    }

    #[getter]
    fn revision(&self) -> u8 {
        self.0.revision
    }

    #[getter]
    fn method(&self) -> &'static str {
        match self.0.method {
            r::Method::Identity => "identity",
            r::Method::Rc4 => "rc4",
            r::Method::Aes128 => "aes-128",
            r::Method::Aes256 => "aes-256",
        }
    }

    #[getter]
    fn key_bits(&self) -> u16 {
        self.0.key_bits
    }

    #[getter]
    fn permissions(&self) -> Permissions {
        Permissions(self.0.permissions)
    }

    #[getter]
    fn authenticated_as(&self) -> &'static str {
        match self.0.authenticated_as {
            r::PasswordKind::User => "user",
            r::PasswordKind::Owner => "owner",
        }
    }

    fn __repr__(&self) -> String {
        format!(
            "Encryption(revision={}, method='{}', key_bits={}, authenticated_as='{}')",
            self.0.revision,
            self.method(),
            self.0.key_bits,
            self.authenticated_as()
        )
    }
}

/// An open PDF document.
#[pyclass(frozen, module = "pawdf._core")]
struct Document(r::Document);

#[pymethods]
impl Document {
    fn __reduce__(&self) -> PyResult<()> {
        Err(pickle::refuse("Document"))
    }

    #[new]
    #[pyo3(signature = (data, password=None))]
    fn new(py: Python<'_>, data: Vec<u8>, password: Option<String>) -> PyResult<Self> {
        py.detach(|| match password {
            Some(pw) => r::Document::from_bytes_with_password(data, &pw),
            None => r::Document::from_bytes(data),
        })
        .map(Document)
        .map_err(to_py_err)
    }

    #[getter]
    fn encryption(&self) -> Option<Encryption> {
        self.0.encryption().map(Encryption)
    }

    fn __len__(&self) -> usize {
        self.0.page_count()
    }

    fn __getitem__(&self, index: &Bound<'_, PyAny>) -> PyResult<Page> {
        let count = self.0.page_count();
        let out_of_range =
            || PyIndexError::new_err(format!("page index {index} out of range ({count} pages)"));
        let index: isize = match index.extract() {
            Ok(i) => i,
            Err(e) if e.is_instance_of::<PyOverflowError>(index.py()) => {
                return Err(out_of_range());
            }
            Err(e) => return Err(e),
        };
        let resolved = if index < 0 {
            count.checked_sub(index.unsigned_abs())
        } else {
            Some(index.unsigned_abs())
        };
        let Some(i) = resolved else {
            return Err(out_of_range());
        };
        self.0.page(i).map(Page).map_err(to_py_err)
    }

    #[getter]
    fn diagnostics(&self, py: Python<'_>) -> PyResult<Py<PyList>> {
        diagnostics(py, self.0.diagnostics())
    }

    /// The document outline (bookmarks). Read on every call. Releases the GIL while parsing.
    fn outline(&self, py: Python<'_>) -> PyResult<Outline> {
        let o = py.detach(|| self.0.outline());
        Ok(Outline {
            items: outline_items(py, o.items)?,
            diagnostics: diagnostics(py, o.diagnostics)?,
        })
    }

    /// The logical structure tree of a tagged PDF; empty when untagged. Read on every call.
    /// Releases the GIL while parsing.
    fn structure_tree(&self, py: Python<'_>) -> PyResult<StructTree> {
        let t = py.detach(|| self.0.structure_tree());
        Ok(StructTree {
            roots: PyOnceLock::new(),
            diagnostics: diagnostics(py, t.diagnostics.clone())?,
            tree: t,
        })
    }

    /// The interactive form fields. Read on every call. Releases the GIL while parsing.
    fn form_fields(&self, py: Python<'_>) -> PyResult<FormFields> {
        let f = py.detach(|| self.0.form_fields());
        Ok(FormFields {
            items: list(py, f.items, FormField)?,
            diagnostics: diagnostics(py, f.diagnostics)?,
        })
    }

    fn __repr__(&self) -> String {
        format!("Document(pages={})", self.0.page_count())
    }
}

/// A Python module implemented in Rust. The name of this module must match
/// the `lib.name` setting in the `Cargo.toml`, else Python will not be able to
/// import the module.
#[pymodule]
mod _core {
    #[pymodule_export]
    use super::{
        Annotation, Annotations, Block, Cell, Color, Destination, Diagnostic, Document,
        EncryptedError, Encryption, FontInfo, FormField, FormFields, Glyph, Image, Layout, Line,
        MarkedContent, MarkedContentRef, ObjectRef, Outline, OutlineItem, Page, PageContent,
        PasswordError, Path, PdfError, Permissions, SoftMask, StructElement, StructTree, Table,
        Tables, UnsupportedEncryptionError, Widget, Word, layout_pdfminer,
        layout_tables_borderless, layout_tables_ruled, layout_tables_tagged,
        layout_text_in_regions,
    };

    #[pymodule_export]
    use super::export::{
        ExportPage, export_html, export_html_page, export_markdown, export_markdown_page,
    };

    #[pymodule_export]
    use super::pickle::_unpickle;

    use pyo3::prelude::*;

    /// Set from Rust: `importlib.metadata` takes most of `import pawdf`.
    #[pymodule_init]
    fn init(m: &Bound<'_, PyModule>) -> PyResult<()> {
        m.add("__version__", env!("CARGO_PKG_VERSION"))
    }
}
