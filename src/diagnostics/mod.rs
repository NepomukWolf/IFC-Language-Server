//! Diagnostic entry points and background-safe document snapshots.
//! Providers stay focused on one validation concern and operate on the parsed data they need plus
//! runtime schema docs.

use std::sync::Arc;

use tower_lsp::lsp_types::Diagnostic;

use crate::document::Document;
use crate::schema::SchemaDoc;
use crate::step;

pub mod code;
pub mod datatype;
pub mod incremental;
pub mod scheduler;
pub mod syntax;

#[derive(Debug)]
pub struct DiagnosticSnapshot {
    statement_index: Option<Arc<step::Document>>,
    statement_edits: incremental::StatementEdits,
    validation_cache: Arc<incremental::ValidationCache>,
    text: Arc<String>,
    schema_name: Option<String>,
}

impl DiagnosticSnapshot {
    pub fn from_document(document: &Document) -> Self {
        Self {
            statement_index: document.statement_index.clone(),
            statement_edits: document.statement_edits.clone(),
            validation_cache: Arc::clone(&document.validation_cache),
            text: Arc::clone(&document.text),
            schema_name: document.schema_name.clone(),
        }
    }

    pub fn schema_name(&self) -> Option<&str> {
        self.schema_name.as_deref()
    }

    pub fn statement_index(&self) -> Option<&step::Document> {
        self.statement_index.as_deref()
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn shared_text(&self) -> &Arc<String> {
        &self.text
    }
}

/// Syntax diagnostics always run; schema-aware passes run only when a schema is available.
#[tracing::instrument(skip_all)]
pub fn collect(
    snapshot: &DiagnosticSnapshot,
    schema: Option<(&str, &SchemaDoc)>,
) -> Vec<Diagnostic> {
    let mut diagnostics = syntax::collect(snapshot);
    if let (Some(parsed), Some((schema_name, schema))) = (snapshot.statement_index(), schema) {
        let (datatype, mode) = incremental::collect(
            parsed,
            snapshot.text(),
            &snapshot.statement_edits,
            &snapshot.validation_cache,
            schema,
            schema_name,
        );
        tracing::info!(?mode, "datatype diagnostics");
        diagnostics.extend(datatype);
    }
    diagnostics
}

#[cfg(test)]
mod tests {
    use super::*;
    fn snapshot_of(text: &str) -> DiagnosticSnapshot {
        DiagnosticSnapshot::from_document(&Document::parse(text.to_string()))
    }

    #[test]
    fn syntax_errors_are_reported_without_a_schema() {
        let snapshot = snapshot_of("FILE_SCHEMA(('IFC4X3'));\n#10=IFCWALL((;\n");

        assert!(!collect(&snapshot, None).is_empty());
    }

    #[test]
    fn reloaded_documents_get_syntax_diagnostics() {
        let mut document =
            Document::new_unloaded("DATA;\n#1=IFCWALL('a);\n#2=IFCSLAB X$);\nENDSEC;\n".into());
        document.reload_parse_state();

        let diagnostics = collect(&DiagnosticSnapshot::from_document(&document), None);

        assert_eq!(
            diagnostics
                .iter()
                .map(|diagnostic| (diagnostic.range, diagnostic.message.as_str()))
                .collect::<Vec<_>>(),
            [
                (
                    tower_lsp::lsp_types::Range::new(
                        tower_lsp::lsp_types::Position::new(1, 11),
                        tower_lsp::lsp_types::Position::new(1, 15),
                    ),
                    "Unclosed string; expected `'`",
                ),
                (
                    tower_lsp::lsp_types::Range::new(
                        tower_lsp::lsp_types::Position::new(2, 11),
                        tower_lsp::lsp_types::Position::new(2, 14),
                    ),
                    "Invalid IFC STEP syntax: expected `(`",
                ),
            ]
        );
    }

    #[test]
    fn valid_file_without_a_schema_has_no_diagnostics() {
        let snapshot = snapshot_of("#10=IFCWALL('gid');\n");

        assert!(collect(&snapshot, None).is_empty());
    }

    #[test]
    fn snapshot_retains_diagnostic_data_after_document_unloads() {
        let mut document = Document::parse("#1=IFCWALL('gid')".to_string());
        let snapshot = DiagnosticSnapshot::from_document(&document);

        document.unload_parse_state();

        assert!(!syntax::collect(&snapshot).is_empty());
    }

    #[test]
    fn snapshot_shares_text_and_retains_its_source_revision() {
        let mut document = Document::parse("#1=IFCWALL($);".to_string());
        let snapshot = DiagnosticSnapshot::from_document(&document);

        assert!(Arc::ptr_eq(&snapshot.text, &document.text));

        document
            .apply_content_changes(&[tower_lsp::lsp_types::TextDocumentContentChangeEvent {
                range: Some(tower_lsp::lsp_types::Range::new(
                    tower_lsp::lsp_types::Position::new(0, 6),
                    tower_lsp::lsp_types::Position::new(0, 10),
                )),
                range_length: None,
                text: "DOOR".to_string(),
            }])
            .expect("replacement should parse");

        assert_eq!(snapshot.shared_text().as_str(), "#1=IFCWALL($);");
        assert_eq!(document.text.as_str(), "#1=IFCDOOR($);");
    }
}
