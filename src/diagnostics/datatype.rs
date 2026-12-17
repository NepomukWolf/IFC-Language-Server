//! Datatype validation diagnostics for IFC entity attributes.
//! This module compares parsed entity-instance arguments against the runtime schema docs and
//! reports arity, reference, primitive, aggregate, enumeration, and select-type mismatches.
//! General EXPRESS `WHERE` rules are intentionally out of scope for the current implementation.

use std::fmt;

use serde_json::{Map, Value, json};
use tower_lsp::lsp_types::{Diagnostic, DiagnosticSeverity};

use crate::diagnostics::code::{self, Code};

use crate::document::{EntityInstanceInfo, EntityTypeIndex, ParameterValue};
use crate::schema::{
    AggregateKind, AggregateTypeRef, BoundValue, EntityAttributeDoc, EntityDoc, NamedTypeKind,
    PrimitiveType, SchemaDoc, SelectTypeDef, TypeDoc, TypeRef, normalize_name,
};

#[tracing::instrument(skip_all)]
pub fn collect_all(
    parsed: &crate::step::Document,
    text: &str,
    entity_types: &EntityTypeIndex,
    schema: &SchemaDoc,
    schema_name: Option<&str>,
) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();

    crate::document::for_each_entity_instance(parsed, text, |instance| {
        validate(
            entity_types,
            schema,
            schema_name,
            &instance,
            &mut diagnostics,
        );
    });

    diagnostics
}

pub(super) fn validate(
    entity_types: &EntityTypeIndex,
    schema: &SchemaDoc,
    schema_name: Option<&str>,
    instance: &EntityInstanceInfo,
    diagnostics: &mut Vec<Diagnostic>,
) {
    if let Some(entity) = schema.entity(&instance.entity_name) {
        validate_instance(entity_types, schema, entity, instance, diagnostics);
    } else {
        diagnostics.push(unknown_entity_diagnostic(instance, schema_name));
    }
}

fn validate_instance(
    entity_types: &EntityTypeIndex,
    schema: &SchemaDoc,
    entity: &EntityDoc,
    instance: &EntityInstanceInfo,
    diagnostics: &mut Vec<Diagnostic>,
) {
    if entity.is_abstract {
        diagnostics.push(code::diagnostic(
            instance.entity_name_range,
            DiagnosticSeverity::ERROR,
            Code::SchemaAbstractEntity,
            format!(
                "{} is abstract and cannot be instantiated; use one of its subtypes",
                entity.name
            ),
            core_data(instance, &entity.name),
        ));
    }

    if instance.parameters.len() != entity.attributes.len() {
        let mut data = core_data(instance, &entity.name);
        data.insert("expected".into(), json!(entity.attributes.len()));
        data.insert("found".into(), json!(instance.parameters.len()));
        diagnostics.push(code::diagnostic(
            instance
                .parameter_list_range
                .unwrap_or(instance.entity_range),
            DiagnosticSeverity::ERROR,
            Code::SchemaAttributeCount,
            format!(
                "{} expects {} attributes but found {}",
                entity.name,
                entity.attributes.len(),
                instance.parameters.len()
            ),
            data,
        ));
    }

    for (index, (value, attribute)) in instance
        .parameters
        .iter()
        .zip(&entity.attributes)
        .enumerate()
    {
        if let Err(mismatch) = validate_value(entity_types, schema, value, attribute) {
            let mut data = core_data(instance, &entity.name);
            data.insert("attribute".into(), json!(attribute.name));
            data.insert("attributeIndex".into(), json!(index));
            mismatch.add_data(&mut data);
            diagnostics.push(code::diagnostic(
                value.range(),
                mismatch.severity(),
                mismatch.code(),
                format!("{}: {}", attribute.name, mismatch),
                data,
            ));
        }
    }
}

/// Fields every `schema/*` diagnostic carries, so clients can group by entity and select the
/// instance without parsing the message.
fn core_data(instance: &EntityInstanceInfo, entity: &str) -> Map<String, Value> {
    let mut data = Map::new();
    if let Some(id) = instance.id {
        data.insert("instance".into(), json!(id));
    }
    data.insert("entity".into(), json!(entity));
    data
}

fn unknown_entity_diagnostic(
    instance: &EntityInstanceInfo,
    schema_name: Option<&str>,
) -> Diagnostic {
    let schema_context = schema_name
        .map(|name| format!(" in selected schema `{}`", name))
        .unwrap_or_else(|| " in the selected schema".to_string());

    let mut data = core_data(instance, &instance.entity_name);
    if let Some(name) = schema_name {
        data.insert("schema".into(), json!(name));
    }
    code::diagnostic(
        instance.entity_name_range,
        DiagnosticSeverity::ERROR,
        Code::SchemaUnknownEntity,
        format!(
            "Unknown IFC entity `{}`{}",
            instance.entity_name, schema_context
        ),
        data,
    )
}

enum Mismatch<'a> {
    RequiredNull,
    OmittedUnsupported,
    DerivedNotOmitted,
    TypedValueName {
        expected: &'a str,
        found: &'a str,
    },
    TypedValueArity {
        type_name: &'a str,
    },
    TypedValueOutsideSelect {
        type_name: &'a str,
    },
    NoSelectOption {
        select: &'a str,
    },
    UntypedSelectValue {
        select: &'a str,
        suggestion: &'a str,
    },
    EnumerationItem {
        items: &'a [String],
        found: &'a str,
    },
    NotEnumeration {
        found: &'static str,
    },
    NotAggregate {
        kind: AggregateKind,
        found: &'static str,
    },
    TooFewItems {
        lower: u32,
        found: usize,
    },
    TooManyItems {
        upper: u32,
        found: usize,
    },
    NotReference {
        expected: &'a str,
        found: &'static str,
    },
    UnresolvedReference {
        id: u32,
    },
    IncompatibleReference {
        expected: &'a str,
        id: u32,
        found: &'a str,
    },
    NotIntegerNumber,
    NotInteger {
        found: &'static str,
    },
    NotNumber {
        found: &'static str,
    },
    RealWithoutDecimalPoint,
    NotString {
        found: &'static str,
    },
    StringTooLong {
        width: usize,
        found: u32,
    },
    StringWrongFixedLength {
        width: usize,
        found: u32,
    },
    NotLogical {
        found: &'static str,
    },
    NotBinary {
        found: &'static str,
    },
}

impl fmt::Display for Mismatch<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Mismatch::RequiredNull => write!(f, "attribute is required and does not allow `$`"),
            Mismatch::OmittedUnsupported => write!(f, "`*` is not supported for this attribute"),
            Mismatch::DerivedNotOmitted => {
                write!(f, "attribute is derived in this entity and must be `*`")
            }
            Mismatch::TypedValueName { expected, found } => write!(
                f,
                "expected typed value `{}` but found `{}`",
                expected, found
            ),
            Mismatch::TypedValueArity { type_name } => write!(
                f,
                "typed value `{}` should contain exactly one argument",
                type_name
            ),
            Mismatch::TypedValueOutsideSelect { type_name } => write!(
                f,
                "typed values are only allowed in SELECT attributes; drop the `{}(...)` wrapper",
                type_name
            ),
            Mismatch::NoSelectOption { select } => {
                write!(f, "value does not match any option of `{}`", select)
            }
            Mismatch::UntypedSelectValue { select, suggestion } => write!(
                f,
                "values of SELECT `{}` must name their type, e.g. `{}(...)`",
                select,
                normalize_name(suggestion)
            ),
            Mismatch::EnumerationItem { items, found } => {
                write!(f, "expected one of {:?} but found `.{}.`", items, found)
            }
            Mismatch::NotEnumeration { found } => {
                write!(f, "expected enumeration value but found {}", found)
            }
            Mismatch::NotAggregate { kind, found } => write!(
                f,
                "expected {} aggregate but found {}",
                kind.as_str(),
                found
            ),
            Mismatch::TooFewItems { lower, found } => {
                write!(f, "expected at least {} items but found {}", lower, found)
            }
            Mismatch::TooManyItems { upper, found } => {
                write!(f, "expected at most {} items but found {}", upper, found)
            }
            Mismatch::NotReference { expected, found } => write!(
                f,
                "expected reference to `{}` but found {}",
                expected, found
            ),
            Mismatch::UnresolvedReference { id } => {
                write!(f, "reference `#{}` does not resolve to a local entity", id)
            }
            Mismatch::IncompatibleReference {
                expected,
                id,
                found,
            } => write!(
                f,
                "expected reference to `{}` but `#{}` points to `{}`",
                expected, id, found
            ),
            Mismatch::NotIntegerNumber => write!(f, "expected integer number"),
            Mismatch::NotInteger { found } => write!(f, "expected integer but found {}", found),
            Mismatch::NotNumber { found } => {
                write!(f, "expected numeric value but found {}", found)
            }
            Mismatch::RealWithoutDecimalPoint => {
                write!(
                    f,
                    "REAL values need a decimal point, e.g. `2.` instead of `2`"
                )
            }
            Mismatch::NotString { found } => write!(f, "expected string but found {}", found),
            Mismatch::StringTooLong { width, found } => write!(
                f,
                "string is {} characters long but at most {} are allowed",
                found, width
            ),
            Mismatch::StringWrongFixedLength { width, found } => write!(
                f,
                "string must be exactly {} characters long but is {}",
                width, found
            ),
            Mismatch::NotLogical { found } => write!(
                f,
                "expected logical/boolean enumeration but found {}",
                found
            ),
            Mismatch::NotBinary { found } => {
                write!(f, "expected binary literal but found {}", found)
            }
        }
    }
}

impl Mismatch<'_> {
    fn code(&self) -> Code {
        match self {
            Mismatch::RequiredNull => Code::SchemaRequiredNull,
            Mismatch::OmittedUnsupported => Code::SchemaOmittedUnsupported,
            Mismatch::DerivedNotOmitted => Code::SchemaDerivedNotOmitted,
            Mismatch::TypedValueName { .. } => Code::SchemaTypedValueName,
            Mismatch::TypedValueArity { .. } => Code::SchemaTypedValueArity,
            Mismatch::TypedValueOutsideSelect { .. } => Code::SchemaTypedValueOutsideSelect,
            Mismatch::NoSelectOption { .. } => Code::SchemaNoSelectOption,
            Mismatch::UntypedSelectValue { .. } => Code::SchemaUntypedSelectValue,
            Mismatch::EnumerationItem { .. } => Code::SchemaEnumerationItem,
            Mismatch::NotEnumeration { .. }
            | Mismatch::NotLogical { .. }
            | Mismatch::NotAggregate { .. }
            | Mismatch::NotReference { .. }
            | Mismatch::NotInteger { .. }
            | Mismatch::NotNumber { .. }
            | Mismatch::NotString { .. }
            | Mismatch::NotBinary { .. } => Code::SchemaWrongValueKind,
            Mismatch::TooFewItems { .. } => Code::SchemaTooFewItems,
            Mismatch::TooManyItems { .. } => Code::SchemaTooManyItems,
            Mismatch::UnresolvedReference { .. } => Code::SchemaUnresolvedReference,
            Mismatch::IncompatibleReference { .. } => Code::SchemaIncompatibleReference,
            Mismatch::NotIntegerNumber => Code::SchemaIntegerHasFraction,
            Mismatch::RealWithoutDecimalPoint => Code::SchemaRealWithoutDecimalPoint,
            Mismatch::StringTooLong { .. } => Code::SchemaStringTooLong,
            Mismatch::StringWrongFixedLength { .. } => Code::SchemaStringWrongLength,
        }
    }

    /// Variant-specific `data` fields; see `docs/diagnostic-codes.md`.
    fn add_data(&self, data: &mut Map<String, Value>) {
        let (expected, found) = match self {
            Mismatch::NotEnumeration { found } => ("enumeration", found),
            Mismatch::NotLogical { found } => ("logical", found),
            Mismatch::NotAggregate { kind, found } => (kind.as_str(), found),
            Mismatch::NotReference { found, .. } => ("reference", found),
            Mismatch::NotInteger { found } => ("integer", found),
            Mismatch::NotNumber { found } => ("number", found),
            Mismatch::NotString { found } => ("string", found),
            Mismatch::NotBinary { found } => ("binary", found),
            _ => return,
        };
        data.insert("expected".into(), json!(expected));
        data.insert("found".into(), json!(found));
    }

    /// Encoding slips that exporters commonly make are warnings; everything else is an error.
    fn severity(&self) -> DiagnosticSeverity {
        match self {
            Mismatch::TypedValueOutsideSelect { .. }
            | Mismatch::UntypedSelectValue { .. }
            | Mismatch::RealWithoutDecimalPoint => DiagnosticSeverity::WARNING,
            _ => DiagnosticSeverity::ERROR,
        }
    }

    fn is_error(&self) -> bool {
        self.severity() == DiagnosticSeverity::ERROR
    }
}

type Validation<'a> = Result<(), Mismatch<'a>>;

fn validate_value<'a>(
    entity_types: &'a EntityTypeIndex,
    schema: &'a SchemaDoc,
    value: &'a ParameterValue,
    attribute: &'a EntityAttributeDoc,
) -> Validation<'a> {
    match value {
        ParameterValue::Omitted { .. } if attribute.allows_omitted => Ok(()),
        _ if attribute.allows_omitted => Err(Mismatch::DerivedNotOmitted),
        ParameterValue::Null { .. } if !attribute.optional => Err(Mismatch::RequiredNull),
        ParameterValue::Omitted { .. } => Err(Mismatch::OmittedUnsupported),
        ParameterValue::Null { .. } => Ok(()),
        _ => validate_non_null_value(entity_types, schema, value, &attribute.ty),
    }
}

fn validate_non_null_value<'a>(
    entity_types: &'a EntityTypeIndex,
    schema: &'a SchemaDoc,
    value: &'a ParameterValue,
    expected: &'a TypeRef,
) -> Validation<'a> {
    if matches!(value, ParameterValue::Malformed { .. }) {
        return Ok(());
    }
    match expected {
        TypeRef::Primitive(primitive) => validate_primitive(value, primitive),
        TypeRef::Aggregate(aggregate) => validate_aggregate(entity_types, schema, value, aggregate),
        TypeRef::GenericEntity { .. } | TypeRef::Generic { .. } => Ok(()),
        TypeRef::Named(named) => match named.kind {
            NamedTypeKind::Entity => {
                validate_entity_reference(entity_types, schema, value, &named.name)
            }
            NamedTypeKind::Type | NamedTypeKind::Unresolved => {
                validate_named_type(entity_types, schema, value, &named.name)
            }
        },
    }
}

fn validate_named_type<'a>(
    entity_types: &'a EntityTypeIndex,
    schema: &'a SchemaDoc,
    value: &'a ParameterValue,
    type_name: &'a str,
) -> Validation<'a> {
    let Some(type_def) = schema.type_decl(type_name) else {
        return Ok(());
    };
    if let TypeDoc::Select(select) = type_def {
        return validate_select(entity_types, schema, value, select);
    }
    // Outside a SELECT, Part 21 writes defined-type values without their type name. A typed
    // value is still checked against the type so that a wrong payload reports the real error.
    let payload = unwrap_inline_typed_value(value, type_name)?;
    validate_defined_payload(entity_types, schema, payload, type_def)?;
    match value {
        ParameterValue::Typed {
            type_name: inline_name,
            ..
        } => Err(Mismatch::TypedValueOutsideSelect {
            type_name: inline_name,
        }),
        _ => Ok(()),
    }
}

/// Checks an untyped value against the underlying definition of an alias or enumeration type.
fn validate_defined_payload<'a>(
    entity_types: &'a EntityTypeIndex,
    schema: &'a SchemaDoc,
    value: &'a ParameterValue,
    type_def: &'a TypeDoc,
) -> Validation<'a> {
    match type_def {
        TypeDoc::Alias(alias) => {
            validate_non_null_value(entity_types, schema, value, &alias.target)
        }
        TypeDoc::Enumeration(enum_def) => validate_enum_value(value, &enum_def.items),
        TypeDoc::Select(select) => validate_select(entity_types, schema, value, select),
    }
}

/// Reduces an inline typed value such as `IFCLABEL('Name')` to the single payload that has to be
/// checked against `type_name`'s underlying definition. Values that are not inline typed pass
/// through unchanged; a wrong inline name or argument count is a mismatch.
fn unwrap_inline_typed_value<'a>(
    value: &'a ParameterValue,
    type_name: &'a str,
) -> Result<&'a ParameterValue, Mismatch<'a>> {
    let ParameterValue::Typed {
        type_name: inline_name,
        inner,
        ..
    } = value
    else {
        return Ok(value);
    };

    if inline_name != type_name {
        return Err(Mismatch::TypedValueName {
            expected: type_name,
            found: inline_name,
        });
    }

    match inner.as_slice() {
        [single] => Ok(single),
        _ => Err(Mismatch::TypedValueArity { type_name }),
    }
}

fn validate_select<'a>(
    entity_types: &'a EntityTypeIndex,
    schema: &'a SchemaDoc,
    value: &'a ParameterValue,
    select: &'a SelectTypeDef,
) -> Validation<'a> {
    let mut options = Vec::new();
    collect_select_options(schema, select, &mut options, 0);
    let no_option = Err(Mismatch::NoSelectOption {
        select: &select.name,
    });

    if options.contains(&SelectOption::Unchecked) {
        return Ok(());
    }

    match value {
        // A typed value matches only the defined type it names; its payload is then checked
        // against that type.
        ParameterValue::Typed { type_name, .. } => {
            let Some((name, type_def)) = options.iter().find_map(|option| match option {
                SelectOption::Defined(name, type_def) if *name == type_name.as_str() => {
                    Some((*name, *type_def))
                }
                _ => None,
            }) else {
                return no_option;
            };
            let payload = unwrap_inline_typed_value(value, name)?;
            validate_defined_payload(entity_types, schema, payload, type_def)
        }
        ParameterValue::Reference { .. } => {
            let accepted = options.iter().any(|option| match option {
                SelectOption::Entity(name) => {
                    validate_entity_reference(entity_types, schema, value, name).is_ok()
                }
                SelectOption::Defined(..) | SelectOption::Unchecked => false,
            });
            if accepted { Ok(()) } else { no_option }
        }
        // Part 21 requires a type name on defined-type values inside a SELECT. Name the first
        // option whose definition the bare value would satisfy, so the fix is clear.
        _ => options
            .iter()
            .find_map(|option| match option {
                SelectOption::Defined(name, type_def)
                    if validate_defined_payload(entity_types, schema, value, type_def).is_ok() =>
                {
                    Some(Err(Mismatch::UntypedSelectValue {
                        select: &select.name,
                        suggestion: name,
                    }))
                }
                _ => None,
            })
            .unwrap_or(no_option),
    }
}

#[derive(PartialEq)]
enum SelectOption<'a> {
    Entity(&'a str),
    /// An alias or enumeration type, keyed by its normalized name.
    Defined(&'a str, &'a TypeDoc),
    /// An option the schema doesn't resolve; the SELECT then accepts any value.
    Unchecked,
}

/// Flattens nested SELECTs into their entity and defined-type options.
fn collect_select_options<'a>(
    schema: &'a SchemaDoc,
    select: &'a SelectTypeDef,
    out: &mut Vec<SelectOption<'a>>,
    depth: usize,
) {
    const MAX_SELECT_DEPTH: usize = 32;
    if depth > MAX_SELECT_DEPTH {
        out.push(SelectOption::Unchecked);
        return;
    }
    for option in &select.options {
        let TypeRef::Named(named) = option else {
            out.push(SelectOption::Unchecked);
            continue;
        };
        if named.kind == NamedTypeKind::Entity {
            out.push(SelectOption::Entity(&named.name));
            continue;
        }
        match schema.type_decl(&named.name) {
            Some(TypeDoc::Select(nested)) => collect_select_options(schema, nested, out, depth + 1),
            Some(type_def) => out.push(SelectOption::Defined(&named.name, type_def)),
            None => out.push(SelectOption::Unchecked),
        }
    }
}

fn validate_enum_value<'a>(value: &'a ParameterValue, items: &'a [String]) -> Validation<'a> {
    match value {
        ParameterValue::Enumeration { value, .. } => {
            if items.contains(value) {
                Ok(())
            } else {
                Err(Mismatch::EnumerationItem {
                    items,
                    found: value,
                })
            }
        }
        _ => Err(Mismatch::NotEnumeration {
            found: value.kind_name(),
        }),
    }
}

fn validate_aggregate<'a>(
    entity_types: &'a EntityTypeIndex,
    schema: &'a SchemaDoc,
    value: &'a ParameterValue,
    aggregate: &'a AggregateTypeRef,
) -> Validation<'a> {
    let ParameterValue::List { items, .. } = value else {
        return Err(Mismatch::NotAggregate {
            kind: aggregate.kind,
            found: value.kind_name(),
        });
    };

    if let Some(bounds) = &aggregate.bounds {
        if let BoundValue::Integer(lower) = bounds.lower
            && items.len() < lower as usize
        {
            return Err(Mismatch::TooFewItems {
                lower,
                found: items.len(),
            });
        }
        if let BoundValue::Integer(upper) = bounds.upper
            && items.len() > upper as usize
        {
            return Err(Mismatch::TooManyItems {
                upper,
                found: items.len(),
            });
        }
    }

    // Report the first error, or failing that the first warning, so a warning on an early item
    // can't hide an error on a later one.
    let mut warning = None;
    for item in items {
        if let Err(mismatch) = validate_non_null_value(entity_types, schema, item, &aggregate.item)
        {
            if mismatch.is_error() {
                return Err(mismatch);
            }
            warning.get_or_insert(mismatch);
        }
    }

    warning.map_or(Ok(()), Err)
}

fn validate_entity_reference<'a>(
    entity_types: &'a EntityTypeIndex,
    schema: &'a SchemaDoc,
    value: &'a ParameterValue,
    expected_entity: &'a str,
) -> Validation<'a> {
    let ParameterValue::Reference { id, .. } = value else {
        return Err(Mismatch::NotReference {
            expected: expected_entity,
            found: value.kind_name(),
        });
    };

    let Some(entity_name) = entity_types.entity_name_by_id(*id) else {
        return Err(Mismatch::UnresolvedReference { id: *id });
    };

    if schema.is_entity_compatible(entity_name, expected_entity) {
        Ok(())
    } else {
        Err(Mismatch::IncompatibleReference {
            expected: expected_entity,
            id: *id,
            found: entity_name,
        })
    }
}

fn validate_primitive<'a>(value: &'a ParameterValue, primitive: &PrimitiveType) -> Validation<'a> {
    let found = value.kind_name();
    match primitive {
        PrimitiveType::Integer => match value {
            ParameterValue::Number { text, .. } if is_integer(text) => Ok(()),
            ParameterValue::Number { .. } => Err(Mismatch::NotIntegerNumber),
            _ => Err(Mismatch::NotInteger { found }),
        },
        PrimitiveType::Real => match value {
            ParameterValue::Number { text, .. } if text.contains('.') => Ok(()),
            ParameterValue::Number { .. } => Err(Mismatch::RealWithoutDecimalPoint),
            _ => Err(Mismatch::NotNumber { found }),
        },
        PrimitiveType::Number => match value {
            ParameterValue::Number { .. } => Ok(()),
            _ => Err(Mismatch::NotNumber { found }),
        },
        PrimitiveType::String { width, fixed } => match value {
            ParameterValue::String { len, .. } => validate_string_width(*len, *width, *fixed),
            _ => Err(Mismatch::NotString { found }),
        },
        PrimitiveType::Logical | PrimitiveType::Boolean => match value {
            ParameterValue::Enumeration { value, .. }
                if matches!(
                    value.as_str(),
                    "TRUE" | "FALSE" | "UNKNOWN" | "T" | "F" | "U"
                ) =>
            {
                Ok(())
            }
            _ => Err(Mismatch::NotLogical { found }),
        },
        PrimitiveType::Binary { .. } => match value {
            ParameterValue::Binary { .. } => Ok(()),
            _ => Err(Mismatch::NotBinary { found }),
        },
    }
}

/// Strings whose length is unknown (malformed escapes) are not width-checked.
fn validate_string_width<'a>(
    len: Option<u32>,
    width: Option<usize>,
    fixed: bool,
) -> Validation<'a> {
    let (Some(found), Some(width)) = (len, width) else {
        return Ok(());
    };
    let len = found as usize;
    if fixed && len != width {
        Err(Mismatch::StringWrongFixedLength { width, found })
    } else if len > width {
        Err(Mismatch::StringTooLong { width, found })
    } else {
        Ok(())
    }
}

fn is_integer(text: &str) -> bool {
    !text.contains(['.', 'E', 'e'])
}

trait AggregateKindDisplay {
    fn as_str(&self) -> &'static str;
}

impl AggregateKindDisplay for AggregateKind {
    fn as_str(&self) -> &'static str {
        match self {
            AggregateKind::Set => "set",
            AggregateKind::Bag => "bag",
            AggregateKind::List => "list",
            AggregateKind::Array => "array",
        }
    }
}

//*----- TESTS BEGIN HERE -----*
#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::Document;
    use crate::schema::{IfcVersion, load_express};
    use tower_lsp::lsp_types::{NumberOrString, Position, Range};

    /// Helper function to parse a document and return the result.
    fn parse_document(text: &str) -> Document {
        Document::parse(text.to_string())
    }

    fn collect(
        document: &Document,
        schema: &SchemaDoc,
        schema_name: Option<&str>,
    ) -> Vec<Diagnostic> {
        let parsed = document
            .statement_index
            .as_deref()
            .expect("document has a statement index");
        let entity_types = crate::document::entity_type_index(parsed, &document.text);
        collect_all(parsed, &document.text, &entity_types, schema, schema_name)
    }

    /// Helper function to load a schema from a fixture source string.
    fn schema_from(source: &str) -> SchemaDoc {
        load_express(IfcVersion::Ifc4Add2Tc1, source).expect("fixture schema should parse")
    }

    /// Helper function to create a test schema from a string.
    fn test_schema() -> SchemaDoc {
        schema_from(
            r#"
            SCHEMA IFC4;
              TYPE IfcLabel = STRING(255);
              END_TYPE;
              TYPE IfcWallTypeEnum = ENUMERATION OF (MOVABLE, USERDEFINED);
              END_TYPE;
              ENTITY IfcRoot;
                GlobalId : IfcLabel;
              END_ENTITY;
              ENTITY IfcWall
                SUBTYPE OF (IfcRoot);
                PredefinedType : OPTIONAL IfcWallTypeEnum;
              END_ENTITY;
            END_SCHEMA;
            "#,
        )
    }

    /// Test that the datatype validator reports mismatched attribute types.
    #[test]
    fn datatype_validator_reports_mismatched_attribute_type() {
        let doc = parse_document("#1=IFCWALL(123,.MOVABLE.);");
        let diagnostics = collect(&doc, &test_schema(), None);

        assert_eq!(diagnostics.len(), 1);
        assert!(diagnostics[0].message.contains("GlobalId"));
        assert!(diagnostics[0].message.contains("expected string"));
    }

    #[test]
    fn datatype_validation_recovers_parameters_before_inside_and_after_a_syntax_error() {
        let doc = parse_document(concat!(
            "#1=IFCWALL(123,.MOVABLE.);\n",
            "#2=IFCWALL(456,.MOVABLE.;\n",
            "#3=IFCWALL(789,.MOVABLE.);\n",
        ));
        let diagnostics = collect(&doc, &test_schema(), None);
        assert_eq!(diagnostics.len(), 3, "{diagnostics:?}");
        assert_eq!(
            diagnostics
                .iter()
                .map(|d| d.range.start.line)
                .collect::<Vec<_>>(),
            [0, 1, 2]
        );
        assert!(
            diagnostics
                .iter()
                .all(|d| d.message.contains("expected string"))
        );
    }

    #[test]
    fn datatype_validation_skips_statements_with_an_unclosed_value() {
        let doc = parse_document(concat!(
            "#1=IFCWALL(123,'abc);\n",
            "#2=IFCWALL(456,(1,(2,.MOVABLE.);\n",
            "#3=IFCWALL(789,.MOVABLE.);\n",
        ));
        let diagnostics = collect(&doc, &test_schema(), None);
        assert_eq!(
            diagnostics
                .iter()
                .map(|d| d.range.start.line)
                .collect::<Vec<_>>(),
            [2],
            "{diagnostics:?}"
        );
    }

    #[test]
    fn datatype_validation_keeps_positions_after_a_malformed_value() {
        let doc = parse_document("#1=IFCWALL(#,.MOVABLE.);\n#2=IFCWALL(1E,#);\n");
        let diagnostics = collect(&doc, &test_schema(), None);
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
    }

    #[test]
    fn datatype_ranges_count_utf16_units_after_non_ascii_text() {
        let prefix = "DATA;\n#1=IFCWALL('é😀',";
        let doc = parse_document(&format!("{prefix}123);\n"));
        let diagnostics = collect(&doc, &test_schema(), None);

        let line_prefix = &prefix[prefix.find('#').unwrap()..];
        let start = line_prefix.encode_utf16().count() as u32;
        assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
        assert_eq!(
            diagnostics[0].range,
            Range::new(Position::new(1, start), Position::new(1, start + 3))
        );
    }

    #[test]
    fn values_nested_to_the_limit_parse_and_validate_within_a_wasm_sized_stack() {
        let depth = crate::step::MAX_NESTING - 1;
        let text = format!(
            "DATA;\n#1=IFCWALL('g',{}1{});\nENDSEC;\n",
            "(".repeat(depth),
            ")".repeat(depth)
        );
        std::thread::Builder::new()
            .stack_size(1 << 20)
            .spawn(move || {
                let doc = parse_document(&text);
                let snapshot = crate::diagnostics::DiagnosticSnapshot::from_document(&doc);
                assert_eq!(crate::diagnostics::syntax::collect(&snapshot), []);
                let instance = doc.entity_instance_by_id(1).expect("instance decodes");
                assert_eq!(instance.parameters.len(), 2);
                assert_eq!(collect(&doc, &test_schema(), None).len(), 1);
            })
            .expect("thread spawns")
            .join()
            .expect("decoding and validation fit the stack");
    }

    /// Test that the datatype validator accepts valid values.
    #[test]
    fn datatype_validator_accepts_valid_values() {
        let doc = parse_document("#1=IFCWALL('gid',.MOVABLE.);");
        let diagnostics = collect(&doc, &test_schema(), None);

        assert!(diagnostics.is_empty(), "{diagnostics:?}");
    }

    /// Test that the datatype validator reports unresolved references.
    #[test]
    fn datatype_validator_reports_unresolved_reference() {
        let doc = parse_document("#1=IFCWALL('gid',#2);");

        let schema = schema_from(
            r#"
            SCHEMA IFC4;
              ENTITY IfcRoot;
                GlobalId : STRING;
              END_ENTITY;
              ENTITY IfcWall
                SUBTYPE OF (IfcRoot);
                Parent : IfcWall;
              END_ENTITY;
            END_SCHEMA;
            "#,
        );

        let diagnostics = collect(&doc, &schema, None);

        assert_eq!(diagnostics.len(), 1);
        assert!(diagnostics[0].message.contains("does not resolve"));
    }

    #[test]
    fn reference_checks_resolve_the_last_definition_of_each_id() {
        let schema = schema_from(
            r#"
            SCHEMA IFC4;
              ENTITY IfcTarget; END_ENTITY;
              ENTITY IfcChild SUBTYPE OF (IfcTarget); END_ENTITY;
              ENTITY IfcOther; END_ENTITY;
              ENTITY IfcHolder;
                A : LIST [1:?] OF IfcTarget;
                B : LIST [1:?] OF IfcTarget;
                C : IfcTarget;
                D : IfcTarget;
              END_ENTITY;
            END_SCHEMA;
            "#,
        );
        let text = "#1=IFCHOLDER((#2,#3),(#9),#4,#5);\n#2=IFCCHILD();\n#3=IFCOTHER();\n#4=IFCTARGET();\n#4=IFCOTHER();\n#5=IFCCHILD();";
        let document = parse_document(text);

        assert_eq!(
            collect(&document, &schema, None)
                .iter()
                .map(|diagnostic| diagnostic.message.as_str())
                .collect::<Vec<_>>(),
            [
                "A: expected reference to `IFCTARGET` but `#3` points to `IFCOTHER`",
                "B: reference `#9` does not resolve to a local entity",
                "C: expected reference to `IFCTARGET` but `#4` points to `IFCOTHER`",
            ]
        );
    }

    /// Test that the datatype validator allows omitted (`*`) values for inherited
    /// attributes that are marked as derived on the concrete entity.
    #[test]
    fn datatype_validator_allows_omitted_for_derived_inherited_attribute() {
        let schema = schema_from(
            r#"
            SCHEMA IFC4;
              TYPE IfcUnitEnum = ENUMERATION OF (LENGTHUNIT);
              END_TYPE;
              TYPE IfcSIPrefix = ENUMERATION OF (MILLI);
              END_TYPE;
              TYPE IfcSIUnitName = ENUMERATION OF (METRE);
              END_TYPE;
              ENTITY IfcDimensionalExponents;
              END_ENTITY;
              ENTITY IfcNamedUnit;
                Dimensions : IfcDimensionalExponents;
                UnitType : IfcUnitEnum;
              END_ENTITY;
              ENTITY IfcSIUnit
                SUBTYPE OF (IfcNamedUnit);
                Prefix : OPTIONAL IfcSIPrefix;
                Name : IfcSIUnitName;
              DERIVE
                SELF\IfcNamedUnit.Dimensions : IfcDimensionalExponents := ?;
              END_ENTITY;
            END_SCHEMA;
            "#,
        );

        let doc = parse_document("#15=IFCSIUNIT(*,.LENGTHUNIT.,.MILLI.,.METRE.);");
        let diagnostics = collect(&doc, &schema, None);

        assert!(diagnostics.is_empty(), "{diagnostics:?}");
    }

    /// Test that the datatype validator accepts inline typed values for selects.
    #[test]
    fn datatype_validator_accepts_inline_typed_values_for_selects() {
        let schema = schema_from(
            r#"
            SCHEMA IFC4;
              TYPE IfcLabel = STRING(255);
              END_TYPE;
              TYPE IfcLengthMeasure = REAL;
              END_TYPE;
              TYPE IfcValue = SELECT (IfcLabel, IfcLengthMeasure);
              END_TYPE;
              ENTITY IfcRoot;
                Name : IfcLabel;
              END_ENTITY;
              ENTITY IfcPropertySingleValue
                SUBTYPE OF (IfcRoot);
                Description : OPTIONAL IfcLabel;
                NominalValue : OPTIONAL IfcValue;
              END_ENTITY;
            END_SCHEMA;
            "#,
        );

        let doc = parse_document(
            "#1=IFCPROPERTYSINGLEVALUE('Name',$,IFCLABEL('Living Room'));\n#2=IFCPROPERTYSINGLEVALUE('Offset',$,IFCLENGTHMEASURE(2.6));",
        );
        let diagnostics = collect(&doc, &schema, None);

        assert!(diagnostics.is_empty(), "{diagnostics:?}");
    }

    #[test]
    fn datatype_validator_reads_the_type_name_before_whitespace_and_comments() {
        let schema = schema_from(
            r#"
            SCHEMA IFC4;
              TYPE IfcLabel = STRING(255);
              END_TYPE;
              TYPE IfcValue = SELECT (IfcLabel);
              END_TYPE;
              ENTITY IfcProp;
                NominalValue : IfcValue;
              END_ENTITY;
            END_SCHEMA;
            "#,
        );
        let doc = parse_document(concat!(
            "#1=IFCPROP(IFCLABEL('x'));\n",
            "#2=IFCPROP(IFCLABEL ('x'));\n",
            "#3=IFCPROP(IFCLABEL/*c*/('x'));\n",
            "#4=IFCPROP(IFCLABEL/*(*/('x'));\n",
        ));
        let diagnostics = collect(&doc, &schema, None);

        assert!(diagnostics.is_empty(), "{diagnostics:?}");
    }

    fn select_schema() -> SchemaDoc {
        schema_from(
            r#"
            SCHEMA IFC4;
              TYPE IfcLabel = STRING(255);
              END_TYPE;
              TYPE IfcIdentifier = IfcLabel;
              END_TYPE;
              TYPE IfcLengthMeasure = REAL;
              END_TYPE;
              TYPE IfcCountMeasure = INTEGER;
              END_TYPE;
              TYPE IfcBoolean = BOOLEAN;
              END_TYPE;
              TYPE IfcWallTypeEnum = ENUMERATION OF (MOVABLE, USERDEFINED);
              END_TYPE;
              TYPE IfcMeasureValue = SELECT (IfcLengthMeasure, IfcCountMeasure);
              END_TYPE;
              TYPE IfcSimpleValue = SELECT (IfcLabel, IfcIdentifier, IfcBoolean);
              END_TYPE;
              TYPE IfcValue = SELECT (IfcMeasureValue, IfcSimpleValue);
              END_TYPE;
              TYPE IfcWallSelect = SELECT (IfcWall, IfcWallTypeEnum);
              END_TYPE;
              TYPE IfcLooseSelect = SELECT (IfcUndeclared, IfcLabel);
              END_TYPE;
              ENTITY IfcRoot;
              END_ENTITY;
              ENTITY IfcWall
                SUBTYPE OF (IfcRoot);
              END_ENTITY;
              ENTITY IfcProperty;
                NominalValue : OPTIONAL IfcValue;
                Wall : OPTIONAL IfcWallSelect;
                ListValues : OPTIONAL LIST [1:?] OF IfcValue;
                Loose : OPTIONAL IfcLooseSelect;
              END_ENTITY;
              ENTITY IfcMisc;
                Count : INTEGER;
                Ratio : REAL;
                Name : IfcLabel;
                Flag : LOGICAL;
                Data : BINARY;
                Kind : IfcWallTypeEnum;
                Parent : IfcRoot;
                Pair : LIST [1:2] OF IfcLabel;
              END_ENTITY;
            END_SCHEMA;
            "#,
        )
    }

    #[test]
    fn datatype_diagnostic_columns_are_utf16_code_units() {
        let diagnostics = rendered_diagnostics(
            "#1=IFCPROPERTY(IFCLABEL('ääää'),$,IFCLABEL('a'),$);
#2=IFCPROPERTY(IFCLABEL('😀'),$,IFCLABEL('a'),$);
#3=IFCPROPERTY(IFCLABEL('ab'),$,IFCLABEL('a'),$);",
        );

        assert_eq!(
            diagnostics,
            [
                "0:34-0:47 Some(Error) schema/wrong-value-kind ListValues: expected list aggregate but found typed value",
                "1:32-1:45 Some(Error) schema/wrong-value-kind ListValues: expected list aggregate but found typed value",
                "2:32-2:45 Some(Error) schema/wrong-value-kind ListValues: expected list aggregate but found typed value",
            ]
        );
    }

    #[test]
    fn diagnostics_carry_structured_data() {
        let doc = parse_document(
            "#2=IFCMISC(1,'r',2,.X.,3,.NOPE.,#2,('a','b'));
#5=IFCMISC(1,2.0);
#6=IFCWALLX();",
        );
        let data: Vec<_> = collect(&doc, &select_schema(), Some("IFC4"))
            .into_iter()
            .map(|diagnostic| {
                let Some(NumberOrString::String(code)) = diagnostic.code else {
                    panic!("every diagnostic has a code");
                };
                assert_eq!(diagnostic.source.as_deref(), Some("ifc"));
                (
                    code,
                    diagnostic.data.expect("schema diagnostics carry data"),
                )
            })
            .collect();

        assert_eq!(
            data,
            [
                (
                    "schema/wrong-value-kind".to_string(),
                    json!({"instance": 2, "entity": "IfcMisc", "attribute": "Ratio",
                        "attributeIndex": 1, "expected": "number", "found": "string"}),
                ),
                (
                    "schema/wrong-value-kind".to_string(),
                    json!({"instance": 2, "entity": "IfcMisc", "attribute": "Name",
                        "attributeIndex": 2, "expected": "string", "found": "number"}),
                ),
                (
                    "schema/wrong-value-kind".to_string(),
                    json!({"instance": 2, "entity": "IfcMisc", "attribute": "Flag",
                        "attributeIndex": 3, "expected": "logical", "found": "enumeration"}),
                ),
                (
                    "schema/wrong-value-kind".to_string(),
                    json!({"instance": 2, "entity": "IfcMisc", "attribute": "Data",
                        "attributeIndex": 4, "expected": "binary", "found": "number"}),
                ),
                (
                    "schema/enumeration-item".to_string(),
                    json!({"instance": 2, "entity": "IfcMisc", "attribute": "Kind",
                        "attributeIndex": 5}),
                ),
                (
                    "schema/incompatible-reference".to_string(),
                    json!({"instance": 2, "entity": "IfcMisc", "attribute": "Parent",
                        "attributeIndex": 6}),
                ),
                (
                    "schema/attribute-count".to_string(),
                    json!({"instance": 5, "entity": "IfcMisc", "expected": 8, "found": 2}),
                ),
                (
                    "schema/unknown-entity".to_string(),
                    json!({"instance": 6, "entity": "IFCWALLX", "schema": "IFC4"}),
                ),
            ]
        );
    }

    fn rendered_diagnostics(text: &str) -> Vec<String> {
        let doc = parse_document(text);
        collect(&doc, &select_schema(), Some("IFC4"))
            .iter()
            .map(|diagnostic| {
                let Range { start, end } = diagnostic.range;
                format!(
                    "{}:{}-{}:{} {:?} {} {}",
                    start.line,
                    start.character,
                    end.line,
                    end.character,
                    diagnostic.severity,
                    match &diagnostic.code {
                        Some(NumberOrString::String(code)) => code.as_str(),
                        _ => "-",
                    },
                    diagnostic.message
                )
            })
            .collect()
    }

    #[test]
    fn binary_and_string_literals_have_distinct_datatypes() {
        let schemas = crate::schema::SchemaDocCollection::new();
        let schema = schemas.get("IFC4").expect("IFC4 is bundled");
        let doc = parse_document("#1=IFCPROPERTYSINGLEVALUE('p',$,IFCLABEL(\"0F\"),$);");
        let diagnostics = collect(&doc, schema, Some("IFC4"));
        assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
        assert_eq!(
            diagnostics[0].message,
            "NominalValue: expected string but found binary"
        );
        assert_eq!(
            diagnostics[0].range,
            Range::new(Position::new(0, 32), Position::new(0, 46))
        );
        let schema = schema_from(
            "SCHEMA IFC4; ENTITY IfcLiteral; Text : STRING; Bits : BINARY; END_ENTITY; END_SCHEMA;",
        );
        let valid = parse_document("#1=IFCLITERAL('text',\"0F\");");
        assert_eq!(collect(&valid, &schema, Some("IFC4")), []);
        let invalid = parse_document("#1=IFCLITERAL(\"0F\",'text');");
        let diagnostics = collect(&invalid, &schema, Some("IFC4"));
        let messages: Vec<_> = diagnostics.iter().map(|d| d.message.as_str()).collect();
        assert_eq!(
            messages,
            [
                "Text: expected string but found binary",
                "Bits: expected binary literal but found string",
            ]
        );
    }

    /// Test that select values matching an option, directly or through nested selects, pass.
    #[test]
    fn datatype_validator_accepts_matching_select_values() {
        let diagnostics = rendered_diagnostics(
            "#1=IFCWALL();
#2=IFCPROPERTY(IFCLABEL('x'),$,$,$);
#3=IFCPROPERTY(IFCLENGTHMEASURE(2.5),$,$,$);
#4=IFCPROPERTY(IFCCOUNTMEASURE(3),$,$,$);
#5=IFCPROPERTY(IFCLABEL('typed'),$,$,$);
#6=IFCPROPERTY(IFCLENGTHMEASURE(1.5),$,$,$);
#7=IFCPROPERTY(IFCIDENTIFIER('a'),$,$,$);
#8=IFCPROPERTY(IFCBOOLEAN(.T.),$,$,$);
#9=IFCPROPERTY(IFCBOOLEAN(.T.),#1,$,$);
#10=IFCPROPERTY($,IFCWALLTYPEENUM(.MOVABLE.),$,$);
#11=IFCPROPERTY($,IFCWALLTYPEENUM(.USERDEFINED.),$,$);
#12=IFCPROPERTY($,$,(IFCLABEL('a'),IFCCOUNTMEASURE(1),IFCLABEL('b')),$);
#13=IFCPROPERTY($,$,$,IFCWALLTYPEENUM(.MOVABLE.));
#14=IFCPROPERTY($,$,$,#1);",
        );

        assert!(diagnostics.is_empty(), "{diagnostics:#?}");
    }

    /// Test the exact diagnostics reported for select values that match no option.
    #[test]
    fn datatype_validator_reports_select_mismatches() {
        let diagnostics = rendered_diagnostics(
            "#1=IFCWALL();
#2=IFCPROPERTY(IFCCOUNTMEASURE(2.5),$,$,$);
#3=IFCPROPERTY(IFCWALLTYPEENUM(.MOVABLE.),$,$,$);
#4=IFCPROPERTY(#1,$,$,$);
#5=IFCPROPERTY(IFCLABEL('a','b'),$,$,$);
#6=IFCPROPERTY(IFCLABEL(1.0),$,$,$);
#7=IFCPROPERTY(.MOVABLE.,$,$,$);
#8=IFCPROPERTY(('a'),$,$,$);
#9=IFCPROPERTY($,#99,$,$);
#10=IFCPROPERTY($,.NOPE.,$,$);
#11=IFCPROPERTY($,IFCLABEL('x'),$,$);
#12=IFCPROPERTY($,$,(IFCLABEL('a'),IFCREAL(1.)),$);
#13=IFCPROPERTY($,$,IFCLABEL('a'),$);
#14=IFCPROPERTY($,$,(),$);
#15=IFCPROPERTY(IFCUNKNOWNTYPE('x'),$,$,$);",
        );

        assert_eq!(
            diagnostics,
            [
                "1:15-1:35 Some(Error) schema/integer-has-fraction NominalValue: expected integer number",
                "2:15-2:41 Some(Error) schema/no-select-option NominalValue: value does not match any option of `IfcValue`",
                "3:15-3:17 Some(Error) schema/no-select-option NominalValue: value does not match any option of `IfcValue`",
                "4:15-4:32 Some(Error) schema/typed-value-arity NominalValue: typed value `IFCLABEL` should contain exactly one argument",
                "5:15-5:28 Some(Error) schema/wrong-value-kind NominalValue: expected string but found number",
                "6:15-6:24 Some(Error) schema/no-select-option NominalValue: value does not match any option of `IfcValue`",
                "7:15-7:20 Some(Error) schema/no-select-option NominalValue: value does not match any option of `IfcValue`",
                "8:17-8:20 Some(Error) schema/no-select-option Wall: value does not match any option of `IfcWallSelect`",
                "9:18-9:24 Some(Error) schema/no-select-option Wall: value does not match any option of `IfcWallSelect`",
                "10:18-10:31 Some(Error) schema/no-select-option Wall: value does not match any option of `IfcWallSelect`",
                "11:20-11:47 Some(Error) schema/no-select-option ListValues: value does not match any option of `IfcValue`",
                "12:20-12:33 Some(Error) schema/wrong-value-kind ListValues: expected list aggregate but found typed value",
                "13:20-13:22 Some(Error) schema/too-few-items ListValues: expected at least 1 items but found 0",
                "14:16-14:35 Some(Error) schema/no-select-option NominalValue: value does not match any option of `IfcValue`",
            ]
        );
    }

    /// Test the exact diagnostics reported for non-select attribute mismatches.
    #[test]
    fn datatype_validator_reports_attribute_mismatches() {
        let diagnostics = rendered_diagnostics(
            "#1=IFCWALL();
#2=IFCMISC(1.5,'r',2,.X.,3,.NOPE.,#99,('a','b','c'));
#3=IFCMISC('1',#1,IFCIDENTIFIER('a'),'t',.T.,'e',#2,'p');
#4=IFCMISC($,*,IFCLABEL('a','b'),.T.,'d',IFCWALLTYPEENUM(.MOVABLE.),#1,());
#5=IFCMISC(1,2.0);
#6=IFCWALLX();",
        );

        assert_eq!(
            diagnostics,
            [
                "1:11-1:14 Some(Error) schema/integer-has-fraction Count: expected integer number",
                "1:15-1:18 Some(Error) schema/wrong-value-kind Ratio: expected numeric value but found string",
                "1:19-1:20 Some(Error) schema/wrong-value-kind Name: expected string but found number",
                "1:21-1:24 Some(Error) schema/wrong-value-kind Flag: expected logical/boolean enumeration but found enumeration",
                "1:25-1:26 Some(Error) schema/wrong-value-kind Data: expected binary literal but found number",
                "1:27-1:33 Some(Error) schema/enumeration-item Kind: expected one of [\"MOVABLE\", \"USERDEFINED\"] but found `.NOPE.`",
                "1:34-1:37 Some(Error) schema/unresolved-reference Parent: reference `#99` does not resolve to a local entity",
                "1:38-1:51 Some(Error) schema/too-many-items Pair: expected at most 2 items but found 3",
                "2:11-2:14 Some(Error) schema/wrong-value-kind Count: expected integer but found string",
                "2:15-2:17 Some(Error) schema/wrong-value-kind Ratio: expected numeric value but found reference",
                "2:18-2:36 Some(Error) schema/typed-value-name Name: expected typed value `IFCLABEL` but found `IFCIDENTIFIER`",
                "2:37-2:40 Some(Error) schema/wrong-value-kind Flag: expected logical/boolean enumeration but found string",
                "2:41-2:44 Some(Error) schema/wrong-value-kind Data: expected binary literal but found enumeration",
                "2:45-2:48 Some(Error) schema/wrong-value-kind Kind: expected enumeration value but found string",
                "2:49-2:51 Some(Error) schema/incompatible-reference Parent: expected reference to `IFCROOT` but `#2` points to `IFCMISC`",
                "2:52-2:55 Some(Error) schema/wrong-value-kind Pair: expected list aggregate but found string",
                "3:11-3:12 Some(Error) schema/required-null Count: attribute is required and does not allow `$`",
                "3:13-3:14 Some(Error) schema/omitted-unsupported Ratio: `*` is not supported for this attribute",
                "3:15-3:32 Some(Error) schema/typed-value-arity Name: typed value `IFCLABEL` should contain exactly one argument",
                "3:37-3:40 Some(Error) schema/wrong-value-kind Data: expected binary literal but found string",
                "3:41-3:67 Some(Warning) schema/typed-value-outside-select Kind: typed values are only allowed in SELECT attributes; drop the `IFCWALLTYPEENUM(...)` wrapper",
                "3:71-3:73 Some(Error) schema/too-few-items Pair: expected at least 1 items but found 0",
                "4:10-4:17 Some(Error) schema/attribute-count IfcMisc expects 8 attributes but found 2",
                "5:3-5:11 Some(Error) schema/unknown-entity Unknown IFC entity `IFCWALLX` in selected schema `IFC4`",
            ]
        );
    }

    /// Test that bare values in SELECT slots are warnings that name a fitting type.
    #[test]
    fn untyped_select_values_are_warnings_naming_a_type() {
        let diagnostics = rendered_diagnostics(
            "#1=IFCWALL();
#2=IFCPROPERTY(.F.,$,$,$);
#3=IFCPROPERTY('no',$,$,$);
#4=IFCPROPERTY(42,$,$,$);
#5=IFCPROPERTY(1.5,.MOVABLE.,$,$);
#6=IFCPROPERTY($,$,(IFCLABEL('a'),'b',.X.),$);",
        );

        assert_eq!(
            diagnostics,
            [
                "1:15-1:18 Some(Warning) schema/untyped-select-value NominalValue: values of SELECT `IfcValue` must name their type, e.g. `IFCBOOLEAN(...)`",
                "2:15-2:19 Some(Warning) schema/untyped-select-value NominalValue: values of SELECT `IfcValue` must name their type, e.g. `IFCLABEL(...)`",
                "3:15-3:17 Some(Warning) schema/untyped-select-value NominalValue: values of SELECT `IfcValue` must name their type, e.g. `IFCCOUNTMEASURE(...)`",
                "4:15-4:18 Some(Warning) schema/untyped-select-value NominalValue: values of SELECT `IfcValue` must name their type, e.g. `IFCLENGTHMEASURE(...)`",
                "4:19-4:28 Some(Warning) schema/untyped-select-value Wall: values of SELECT `IfcWallSelect` must name their type, e.g. `IFCWALLTYPEENUM(...)`",
                "5:19-5:42 Some(Error) schema/no-select-option ListValues: value does not match any option of `IfcValue`",
            ]
        );
    }

    /// Test that typed values are accepted only inside SELECTs and still have their payload checked.
    #[test]
    fn typed_values_outside_selects_are_warnings() {
        let diagnostics = rendered_diagnostics(
            "#1=IFCWALL();
#2=IFCMISC(1,2.,'n',.T.,\"0\",.MOVABLE.,#1,('a'));
#3=IFCMISC(1,2.,IFCLABEL('n'),.T.,\"0\",.MOVABLE.,#1,(IFCLABEL('a')));
#4=IFCMISC(1,2.,IFCLABEL(1.),.T.,\"0\",IFCWALLTYPEENUM(.NOPE.),#1,('a'));",
        );

        assert_eq!(
            diagnostics,
            [
                "2:16-2:29 Some(Warning) schema/typed-value-outside-select Name: typed values are only allowed in SELECT attributes; drop the `IFCLABEL(...)` wrapper",
                "2:51-2:66 Some(Warning) schema/typed-value-outside-select Pair: typed values are only allowed in SELECT attributes; drop the `IFCLABEL(...)` wrapper",
                "3:16-3:28 Some(Error) schema/wrong-value-kind Name: expected string but found number",
                "3:37-3:60 Some(Error) schema/enumeration-item Kind: expected one of [\"MOVABLE\", \"USERDEFINED\"] but found `.NOPE.`",
            ]
        );
    }

    fn real_schema() -> SchemaDoc {
        schema_from(
            r#"
            SCHEMA IFC4;
              TYPE IfcLengthMeasure = REAL;
              END_TYPE;
              TYPE IfcValue = SELECT (IfcLengthMeasure);
              END_TYPE;
              ENTITY IfcPoint;
                Coordinates : LIST [1:3] OF IfcLengthMeasure;
                Ratio : REAL;
                Amount : NUMBER;
                Choice : OPTIONAL IfcValue;
              END_ENTITY;
            END_SCHEMA;
            "#,
        )
    }

    fn messages(text: &str, schema: &SchemaDoc) -> Vec<String> {
        collect(&parse_document(text), schema, None)
            .into_iter()
            .map(|d| format!("{:?} {}", d.severity.unwrap(), d.message))
            .collect()
    }

    /// Test that REAL values need a decimal point while NUMBER accepts integers.
    #[test]
    fn real_values_need_a_decimal_point() {
        let schema = real_schema();
        assert_eq!(
            messages(
                "#1=IFCPOINT((2.,0.,-1.5E3),0.5,7,IFCLENGTHMEASURE(1.));",
                &schema
            ),
            Vec::<String>::new()
        );
        let warning =
            "Warning Coordinates: REAL values need a decimal point, e.g. `2.` instead of `2`";
        assert_eq!(
            messages("#1=IFCPOINT((2,0.,0.),1.,1.,$);", &schema),
            [warning]
        );
        assert_eq!(
            messages("#1=IFCPOINT((0.,1E5),1,1,IFCLENGTHMEASURE(3));", &schema),
            [
                warning,
                "Warning Ratio: REAL values need a decimal point, e.g. `2.` instead of `2`",
                "Warning Choice: REAL values need a decimal point, e.g. `2.` instead of `2`",
            ]
        );
    }

    /// Test that an error on a later aggregate item isn't hidden by a warning on an earlier one.
    #[test]
    fn aggregate_errors_take_precedence_over_warnings() {
        assert_eq!(
            messages("#1=IFCPOINT((2,'x'),1.,1.,$);", &real_schema()),
            ["Error Coordinates: expected numeric value but found string"]
        );
    }

    /// Test that ABSTRACT entities are reported and their subtypes are not.
    #[test]
    fn abstract_entities_cannot_be_instantiated() {
        let schema = schema_from(
            r#"
            SCHEMA IFC4;
              ENTITY IfcRoot ABSTRACT SUPERTYPE OF (ONEOF (IfcObject));
              END_ENTITY;
              ENTITY IfcObject ABSTRACT SUPERTYPE OF (IfcWall) SUBTYPE OF (IfcRoot);
              END_ENTITY;
              ENTITY IfcWall SUPERTYPE OF (ONEOF (IfcWallStandardCase)) SUBTYPE OF (IfcObject);
              END_ENTITY;
              ENTITY IfcWallStandardCase SUBTYPE OF (IfcWall);
              END_ENTITY;
            END_SCHEMA;
            "#,
        );
        assert!(schema.entity("IfcRoot").unwrap().is_abstract);
        assert!(schema.entity("IfcObject").unwrap().is_abstract);
        assert!(!schema.entity("IfcWall").unwrap().is_abstract);

        let doc = parse_document(
            "#1=IFCROOT();\n#2=IFCOBJECT();\n#3=IFCWALL();\n#4=IFCWALLSTANDARDCASE();",
        );
        let diagnostics = collect(&doc, &schema, None);
        assert_eq!(
            diagnostics
                .iter()
                .map(|d| (d.range, d.severity, d.message.as_str()))
                .collect::<Vec<_>>(),
            [
                (
                    Range::new(Position::new(0, 3), Position::new(0, 10)),
                    Some(DiagnosticSeverity::ERROR),
                    "IfcRoot is abstract and cannot be instantiated; use one of its subtypes",
                ),
                (
                    Range::new(Position::new(1, 3), Position::new(1, 12)),
                    Some(DiagnosticSeverity::ERROR),
                    "IfcObject is abstract and cannot be instantiated; use one of its subtypes",
                ),
            ]
        );
    }

    /// Test that bundled schemas mark IfcRoot abstract, matching the issue's example.
    #[test]
    fn bundled_ifc4_marks_ifcroot_abstract() {
        let schemas = crate::schema::SchemaDocCollection::new();
        let schema = schemas.get("IFC4").expect("IFC4 is bundled");
        assert!(schema.entity("IfcRoot").unwrap().is_abstract);
        assert!(!schema.entity("IfcWall").unwrap().is_abstract);
    }

    /// Test STRING(n) and STRING(n) FIXED widths, counted after decoding escapes.
    #[test]
    fn string_widths_are_checked_after_decoding() {
        let schema = schema_from(
            r#"
            SCHEMA IFC4;
              TYPE IfcGloballyUniqueId = STRING(22) FIXED;
              END_TYPE;
              TYPE IfcShort = STRING(3);
              END_TYPE;
              ENTITY IfcItem;
                GlobalId : IfcGloballyUniqueId;
                Short : IfcShort;
                Free : STRING;
              END_ENTITY;
            END_SCHEMA;
            "#,
        );
        let valid = "#1=IFCITEM('0bdu7GZSFQoZ0LKilH7tB1','a''b','any length at all');\n\
                     #2=IFCITEM('0bdu7GZSFQoZ0LKilH7tB1','\\X2\\00E400F6\\X0\\x','');\n\
                     #3=IFCITEM('0bdu7GZSFQoZ0LKilH7tB1','\\q malformed, not checked','');";
        assert_eq!(messages(valid, &schema), Vec::<String>::new());

        assert_eq!(
            messages(
                "#1=IFCITEM('0bdu7GZSFQoZ0LKilH7t','abcd','');\n\
                 #2=IFCITEM('0bdu7GZSFQoZ0LKilH7tB1xx','\\X\\E4bcd','');",
                &schema
            ),
            [
                "Error GlobalId: string must be exactly 22 characters long but is 20",
                "Error Short: string is 4 characters long but at most 3 are allowed",
                "Error GlobalId: string must be exactly 22 characters long but is 24",
                "Error Short: string is 4 characters long but at most 3 are allowed",
            ]
        );
    }

    const SUBCONTEXT_SCHEMA: &str = r#"
        SCHEMA IFC4;
          ENTITY IfcDirection;
          END_ENTITY;
          ENTITY IfcContext;
            CoordinateSpaceDimension : IfcDimensionCount;
            TrueNorth : OPTIONAL IfcDirection;
            Label : OPTIONAL IfcLabel;
          END_ENTITY;
          ENTITY IfcSubContext
            SUBTYPE OF (IfcContext);
          DERIVE
            SELF\IfcContext.CoordinateSpaceDimension : IfcDimensionCount := ?;
            SELF\IfcContext.TrueNorth : IfcDirection := ?;
          END_ENTITY;
          TYPE IfcDimensionCount = INTEGER;
          END_TYPE;
          TYPE IfcLabel = STRING;
          END_TYPE;
        END_SCHEMA;
    "#;

    fn subcontext_messages(args: &str) -> Vec<String> {
        let schema = schema_from(SUBCONTEXT_SCHEMA);
        let doc = parse_document(&format!("#1=IFCDIRECTION();\n#2=IFCSUBCONTEXT({args});"));
        collect(&doc, &schema, None)
            .into_iter()
            .map(|d| d.message)
            .collect()
    }

    #[test]
    fn derived_attribute_accepts_only_omitted() {
        assert!(subcontext_messages("*,*,'x'").is_empty());
    }

    #[test]
    fn derived_mandatory_attribute_rejects_null_with_derived_message() {
        assert_eq!(
            subcontext_messages("$,*,$"),
            ["CoordinateSpaceDimension: attribute is derived in this entity and must be `*`"]
        );
    }

    #[test]
    fn derived_optional_attribute_rejects_null_with_derived_message() {
        assert_eq!(
            subcontext_messages("*,$,$"),
            ["TrueNorth: attribute is derived in this entity and must be `*`"]
        );
    }

    #[test]
    fn derived_attribute_rejects_a_value() {
        assert_eq!(
            subcontext_messages("3,#1,$"),
            [
                "CoordinateSpaceDimension: attribute is derived in this entity and must be `*`",
                "TrueNorth: attribute is derived in this entity and must be `*`",
            ]
        );
    }

    #[test]
    fn non_derived_attribute_keeps_omitted_rejection() {
        assert_eq!(
            subcontext_messages("*,*,*"),
            ["Label: `*` is not supported for this attribute"]
        );
    }
}
