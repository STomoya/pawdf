//! `pawdf.export`: pages as HTML or Markdown.

use pawdf_export::{Error, Node, Options, PageExport};
use pawdf_layout::pdfminer::Params;

use super::*;

/// One exported page.
#[pyclass(frozen, module = "pawdf._core")]
pub(crate) struct ExportPage {
    #[pyo3(get)]
    pub(crate) text: String,
    pub(crate) path: Vec<(u8, Arc<str>)>,
    #[pyo3(get)]
    pub(crate) continues: String,
    #[pyo3(get)]
    pub(crate) removed: Vec<String>,
    #[pyo3(get)]
    pub(crate) diagnostics: Py<PyList>,
}

#[pymethods]
impl ExportPage {
    #[getter]
    pub(crate) fn path(&self) -> Vec<(u8, &str)> {
        self.path.iter().map(|(l, s)| (*l, &**s)).collect()
    }

    fn __reduce__(&self, py: Python<'_>) -> PyResult<pickle::Reduced> {
        pickle::reduce(self, py)
    }

    fn __str__(&self) -> &str {
        &self.text
    }

    fn __repr__(&self, py: Python<'_>) -> String {
        format!(
            "ExportPage(chars={}, removed={}, diagnostics={})",
            self.text.chars().count(),
            self.removed.len(),
            self.diagnostics.bind(py).len()
        )
    }
}

/// Of a page, and of the first half of a cut paragraph.
type Writers = (fn(&[Node]) -> String, fn(&str) -> String);

/// Exports with the GIL released, then builds the Python objects.
fn run(
    py: Python<'_>,
    params: Params,
    (write, start): Writers,
    export: impl Send + FnOnce(&Options) -> Result<Vec<PageExport>, Error>,
) -> PyResult<Vec<ExportPage>> {
    let pages = py.detach(|| {
        let pages = export(&Options { params })?;
        let text = |p: PageExport| {
            (
                write(&p.nodes),
                p.path,
                start(&p.continues),
                p.removed,
                p.diagnostics,
            )
        };
        Ok(pages.into_iter().map(text).collect::<Vec<_>>())
    });
    let pages = pages.map_err(|e| match e {
        Error::Reader(e) => to_py_err(e),
        Error::Layout(e) => PyValueError::new_err(e.to_string()),
    })?;
    pages
        .into_iter()
        .map(|(text, path, continues, removed, found)| {
            Ok(ExportPage {
                text,
                path,
                continues,
                removed,
                diagnostics: diagnostics(py, found)?,
            })
        })
        .collect()
}

macro_rules! exporters {
    ($($(#[$doc:meta])* $whole:ident, $single:ident, $write:path, $start:path;)*) => {$(
        $(#[$doc])*
        #[pyfunction]
        #[pyo3(signature = (doc, *, line_overlap=0.5, char_margin=2.0, line_margin=0.5, word_margin=0.1, boxes_flow=Some(0.5), detect_vertical=false))]
        #[allow(clippy::too_many_arguments)]
        pub(crate) fn $whole(
            py: Python<'_>,
            doc: &Bound<'_, Document>,
            line_overlap: f64,
            char_margin: f64,
            line_margin: f64,
            word_margin: f64,
            boxes_flow: Option<f64>,
            detect_vertical: bool,
        ) -> PyResult<Vec<ExportPage>> {
            let params = Params {
                line_overlap,
                char_margin,
                line_margin,
                word_margin,
                boxes_flow,
                detect_vertical,
                ..Params::default()
            };
            let doc = &doc.get().0;
            run(py, params, ($write, $start), |o| pawdf_export::document(doc, o))
        }

        $(#[$doc])*
        #[pyfunction]
        #[pyo3(signature = (page, *, line_overlap=0.5, char_margin=2.0, line_margin=0.5, word_margin=0.1, boxes_flow=Some(0.5), detect_vertical=false))]
        #[allow(clippy::too_many_arguments)]
        pub(crate) fn $single(
            py: Python<'_>,
            page: &Bound<'_, Page>,
            line_overlap: f64,
            char_margin: f64,
            line_margin: f64,
            word_margin: f64,
            boxes_flow: Option<f64>,
            detect_vertical: bool,
        ) -> PyResult<ExportPage> {
            let params = Params {
                line_overlap,
                char_margin,
                line_margin,
                word_margin,
                boxes_flow,
                detect_vertical,
                ..Params::default()
            };
            let page = &page.get().0;
            let export = |o: &Options| Ok(vec![pawdf_export::page(page, o)?]);
            let out = run(py, params, ($write, $start), export)?.pop();
            out.ok_or_else(|| PyRuntimeError::new_err("no page was exported"))
        }
    )*};
}

exporters! {
    /// Exports to HTML. Releases the GIL while reading and analyzing.
    export_html, export_html_page, pawdf_export::html, pawdf_export::html_start;
    /// Exports to Markdown. Releases the GIL while reading and analyzing.
    export_markdown, export_markdown_page, pawdf_export::markdown, pawdf_export::markdown_start;
}
