//! Stable diagnostic codes and the one place diagnostics are built.
//! Codes are a public contract (see `docs/diagnostic-codes.md`): never rename or reuse one.

use std::sync::LazyLock;

use serde_json::{Map, Value};
use tower_lsp::lsp_types::{
    CodeDescription, Diagnostic, DiagnosticSeverity, NumberOrString, Range, Url,
};

pub const SOURCE: &str = "ifc";

const CATALOGUE: &str =
    "https://github.com/NepomukWolf/IFC-Language-Server/blob/dev/docs/diagnostic-codes.md";

macro_rules! codes {
    ($($variant:ident => $code:literal,)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Code {
            $($variant,)*
        }

        impl Code {
            pub const ALL: &[Code] = &[$(Code::$variant,)*];

            pub fn as_str(self) -> &'static str {
                match self {
                    $(Code::$variant => $code,)*
                }
            }
        }
    };
}

codes! {
    SyntaxMissingToken => "syntax/missing-token",
    SyntaxMissingEndsec => "syntax/missing-endsec",
    SyntaxUnclosedString => "syntax/unclosed-string",
    SyntaxUnclosedComment => "syntax/unclosed-comment",
    SyntaxInvalid => "syntax/invalid",
    LimitTooDeep => "limit/too-deep",
    LimitTooLarge => "limit/too-large",
    SchemaUnknownEntity => "schema/unknown-entity",
    SchemaAbstractEntity => "schema/abstract-entity",
    SchemaAttributeCount => "schema/attribute-count",
    SchemaRequiredNull => "schema/required-null",
    SchemaOmittedUnsupported => "schema/omitted-unsupported",
    SchemaDerivedNotOmitted => "schema/derived-not-omitted",
    SchemaWrongValueKind => "schema/wrong-value-kind",
    SchemaTypedValueName => "schema/typed-value-name",
    SchemaTypedValueArity => "schema/typed-value-arity",
    SchemaTypedValueOutsideSelect => "schema/typed-value-outside-select",
    SchemaNoSelectOption => "schema/no-select-option",
    SchemaUntypedSelectValue => "schema/untyped-select-value",
    SchemaEnumerationItem => "schema/enumeration-item",
    SchemaTooFewItems => "schema/too-few-items",
    SchemaTooManyItems => "schema/too-many-items",
    SchemaUnresolvedReference => "schema/unresolved-reference",
    SchemaIncompatibleReference => "schema/incompatible-reference",
    SchemaIntegerHasFraction => "schema/integer-has-fraction",
    SchemaRealWithoutDecimalPoint => "schema/real-without-decimal-point",
    SchemaStringTooLong => "schema/string-too-long",
    SchemaStringWrongLength => "schema/string-wrong-length",
}

/// Parsed once: large files can carry tens of thousands of diagnostics.
static HREFS: LazyLock<Vec<Url>> = LazyLock::new(|| {
    Code::ALL
        .iter()
        .map(|code| {
            // GitHub's anchor for the heading `` ### `syntax/invalid` `` drops the `/`.
            let anchor = code.as_str().replace('/', "");
            Url::parse(&format!("{CATALOGUE}#{anchor}")).expect("catalogue URL is valid")
        })
        .collect()
});

impl Code {
    pub fn href(self) -> &'static Url {
        // `Code::ALL` lists the variants in declaration order.
        &HREFS[self as usize]
    }
}

pub fn diagnostic(
    range: Range,
    severity: DiagnosticSeverity,
    code: Code,
    message: String,
    data: Map<String, Value>,
) -> Diagnostic {
    Diagnostic {
        range,
        severity: Some(severity),
        code: Some(NumberOrString::String(code.as_str().to_string())),
        code_description: Some(CodeDescription {
            href: code.href().clone(),
        }),
        source: Some(SOURCE.to_string()),
        message,
        data: (!data.is_empty()).then_some(Value::Object(data)),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_unique_and_well_formed() {
        let mut seen = std::collections::HashSet::new();
        for code in Code::ALL {
            let text = code.as_str();
            assert!(seen.insert(text), "duplicate code {text}");
            let (category, name) = text.split_once('/').expect("category/name");
            assert!(!category.is_empty() && category.bytes().all(|b| b.is_ascii_lowercase()));
            assert!(
                !name.is_empty() && name.bytes().all(|b| b.is_ascii_lowercase() || b == b'-'),
                "{text}"
            );
        }
    }

    #[test]
    fn every_code_has_a_catalogue_section() {
        let catalogue = include_str!("../../docs/diagnostic-codes.md");
        for code in Code::ALL {
            let heading = format!("\n### `{}`\n", code.as_str());
            assert!(catalogue.contains(&heading), "missing heading {heading:?}");
        }
    }

    #[test]
    fn href_points_at_the_code_anchor() {
        assert_eq!(
            Code::SchemaWrongValueKind.href().as_str(),
            format!("{CATALOGUE}#schemawrong-value-kind")
        );
    }
}
