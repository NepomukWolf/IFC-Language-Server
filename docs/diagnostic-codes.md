# Diagnostic codes

Every diagnostic the server publishes carries:

- `source`: `"ifc"`
- `code`: one of the 28 codes below (5 `syntax/`, 2 `limit/`, 21 `schema/`)
- `codeDescription.href`: a link to the code's section in [Reference](#reference)
- `data`: structured context, so clients can group, filter and select without parsing `message`

`code` and `data` are a public contract. `message` is for people and may change.

## Principles

- **Stable.** A shipped code is never renamed or reused; it can only be deprecated.
  Message text may change freely.
- **One code per distinct cause/fix.** Two problems get different codes if a user would
  fix them differently or want to filter/suppress them separately.
- **Context goes in `data`, not in the code.** No `schema/enumeration-item/IfcWall`.
  Grouping by entity/attribute uses `data.entity` + `data.attribute`.
- **Flat, two levels, kebab-case:** `<category>/<name>`. Clients filter by category prefix.
- **Catch-all codes are documented as such** ("anything not covered by a more specific
  code"), so splitting a more specific code out of them later is not a breaking change.
- `source` = `"ifc"` for all codes below.
- `codeDescription.href` points to this repo's catalogue page, one anchor per code.

## Categories

| Prefix | Meaning |
|---|---|
| `syntax/` | The file is not valid STEP (ISO 10303-21). |
| `limit/` | A limit of this server was hit; the file itself may be valid. Validation stops there. |
| `schema/` | The file is valid STEP but violates the IFC schema. |
| `header/` | Reserved for header section checks (FILE_SCHEMA, FILE_DESCRIPTION, FILE_NAME). None today. |
| `SPS001`, `GEM001`, ... | Reserved: normative buildingSMART rules use their rule id verbatim. |

## syntax/* (`src/diagnostics/syntax.rs`, `Problem`)

| Code | Today | Sev | Example message | `data` | Notes |
|---|---|---|---|---|---|
| `syntax/missing-token` | `Missing(char)` | E | Missing `;` | `token`: `";"` or `")"` | |
| `syntax/missing-endsec` | `MissingSectionEnd` | E | Missing `ENDSEC;` | | |
| `syntax/unclosed-string` | `UnclosedString` | E | Unclosed string; expected `'` | | |
| `syntax/unclosed-comment` | `UnclosedComment` | E | Unclosed comment; expected `*/` | | |
| `syntax/invalid` | `Invalid` | E | Invalid IFC STEP syntax: invalid exponent | | Catch-all. Message gains the parser's reason (below). |

Parser reasons that end up in `syntax/invalid` (`src/step.rs`, `src/step/reader.rs`), now
named in the message: `unexpected value`, `expected ;` / `expected )` with a non-empty span,
`invalid instance id`, `expected entity name`, `expected name`, `unexpected trailing text`,
`expected parameter`, `invalid binary`, `invalid reference`, `invalid enumeration`,
`unclosed enumeration`, `invalid exponent`. Any of these can be split into its own code later.

## limit/* (`src/diagnostics/syntax.rs`, `Problem`)

| Code | Today | Sev | Example message | `data` | Notes |
|---|---|---|---|---|---|
| `limit/too-deep` | `TooDeep` | E | Values nested more than 256 levels deep are not supported | `limit`: 256 | Was `syntax/too-deep` in the issue. |
| `limit/too-large` | `TooLarge` | E | Documents of 4294967295 bytes or more are not supported | `limit`: 4294967295 | Was `syntax/too-large` in the issue. |

## schema/*: instance level (`src/diagnostics/datatype.rs`)

| Code | Today | Sev | Example message | `data` (besides the common core) |
|---|---|---|---|---|
| `schema/unknown-entity` | `unknown_entity_diagnostic` | E | Unknown IFC entity `IFCFOO` in selected schema `IFC4` | `schema` |
| `schema/abstract-entity` | `is_abstract` check | E | IfcRoot is abstract and cannot be instantiated | |
| `schema/attribute-count` | count check | E | IfcWall expects 9 attributes but found 8 | `expected`, `found` |

## schema/*: attribute level (`Mismatch`, message prefixed with `<Attribute>: `)

### Null / omitted

| Code | Variant | Sev | Example message |
|---|---|---|---|
| `schema/required-null` | `RequiredNull` | E | attribute is required and does not allow `$` |
| `schema/omitted-unsupported` | `OmittedUnsupported` | E | `*` is not supported for this attribute |
| `schema/derived-not-omitted` | `DerivedNotOmitted` | E | attribute is derived in this entity and must be `*` |

### Kind of value

| Code | Variant(s) | Sev | Example message | `data` |
|---|---|---|---|---|
| `schema/wrong-value-kind` | `NotEnumeration`, `NotLogical`, `NotAggregate`, `NotReference`, `NotInteger`, `NotNumber`, `NotString`, `NotBinary` | E | expected string but found number | `expected`: `enumeration`, `logical`, `set`/`bag`/`list`/`array`, `reference`, `integer`, `number`, `string`, `binary`; `found`: kind of the value written |

### Typed values / SELECT

| Code | Variant | Sev | Example message |
|---|---|---|---|
| `schema/typed-value-name` | `TypedValueName` | E | expected typed value `IFCLABEL` but found `IFCTEXT` |
| `schema/typed-value-arity` | `TypedValueArity` | E | typed value `IFCLABEL` should contain exactly one argument |
| `schema/typed-value-outside-select` | `TypedValueOutsideSelect` | W | typed values are only allowed in SELECT attributes; drop the `IFCLABEL(...)` wrapper |
| `schema/no-select-option` | `NoSelectOption` | E | value does not match any option of `IfcValue` |
| `schema/untyped-select-value` | `UntypedSelectValue` | W | values of SELECT `IfcValue` must name their type, e.g. `IFCLABEL(...)` |

### Enumerations

| Code | Variant | Sev | Example message |
|---|---|---|---|
| `schema/enumeration-item` | `EnumerationItem` | E | expected one of [...] but found `.FOO.` |

### Aggregates

| Code | Variant | Sev | Example message |
|---|---|---|---|
| `schema/too-few-items` | `TooFewItems` | E | expected at least 3 items but found 2 |
| `schema/too-many-items` | `TooManyItems` | E | expected at most 3 items but found 4 |

### References

| Code | Variant | Sev | Example message | Notes |
|---|---|---|---|---|
| `schema/unresolved-reference` | `UnresolvedReference` | E | reference `#42` does not resolve to a local entity | |
| `schema/incompatible-reference` | `IncompatibleReference` | E | expected reference to `IFCROOT` but `#42` points to `IFCMISC` | Later: `relatedInformation` → `#42` |

### Value notation

The value has the right kind; only its notation or length is wrong.

| Code | Variant | Sev | Example message | Notes |
|---|---|---|---|---|
| `schema/integer-has-fraction` | `NotIntegerNumber` | E | expected integer number | A number, but with `.` or exponent |
| `schema/real-without-decimal-point` | `RealWithoutDecimalPoint` | W | REAL values need a decimal point, e.g. `2.` instead of `2` | |
| `schema/string-too-long` | `StringTooLong` | E | string is 300 characters long but at most 255 are allowed | |
| `schema/string-wrong-length` | `StringWrongFixedLength` | E | string must be exactly 22 characters long but is 21 | e.g. GlobalId |

## Common `data` core for schema diagnostics

Every `schema/*` diagnostic carries:

| Field | Example | Notes |
|---|---|---|
| `instance` | `123` | STEP instance id (`#123`); omitted if the instance has no id |
| `entity` | `"IfcWall"` | Schema spelling; for `schema/unknown-entity` the name as written |
| `attribute` | `"PredefinedType"` | Attribute-level codes only |
| `attributeIndex` | `8` | 0-based; attribute-level codes only |

## Reference

`found` in `data` is one of: `reference`, `enumeration`, `string`, `binary`, `number`, `null`,
`omitted value`, `aggregate`, `typed value`, `unknown value`, `malformed value`.

### `syntax/missing-token`

A statement or a parameter list is not closed. `data.token` is `";"` or `")"`.

```
#1=IFCWALL('gid')
#2=IFCWALL('next');
```

Usual causes: a hand edit that dropped a `;` or `)`, or a file truncated mid-statement.

### `syntax/missing-endsec`

A section (`HEADER;` or `DATA;`) is not closed with `ENDSEC;` before the next section or the end
of the file.

```
HEADER;
FILE_SCHEMA(('IFC4'));
DATA;
```

Usual causes: a truncated file, or two files concatenated.

### `syntax/unclosed-string`

A string has no closing `'`. Reported at the opening quote, up to the end of its line.

```
#1=IFCWALL('Anna's wall');
```

Usual causes: an apostrophe inside a string that is not doubled (`'Anna''s wall'`).

### `syntax/unclosed-comment`

A `/*` comment has no closing `*/`.

Usual causes: a hand edit, or a truncated file.

### `syntax/invalid`

Anything that is not valid STEP and is not covered by a more specific `syntax/` code. The
message names the parser's reason, e.g. `Invalid IFC STEP syntax: unexpected value`.

```
#1=IFCCARTESIANPOINT((1.0,2x,3.0));
```

Usual causes: a broken exporter or a hand edit. More specific codes may be split out of this one
later.

### `limit/too-deep`

Values are nested more than `data.limit` (256) levels deep. The server stops reading the
statement; the file may still be valid.

### `limit/too-large`

The document is `data.limit` (4294967295) bytes or larger. The server does not validate it; the
file may still be valid.

### `schema/unknown-entity`

The entity name is not part of the selected schema (`data.schema`, when known).

```
FILE_SCHEMA(('IFC2X3'));
...
#1=IFCALIGNMENT(...);
```

Usual causes: the wrong schema in `FILE_SCHEMA`, e.g. an IFC4 file declared as IFC2X3, or a typo.
Many of these at once usually mean a schema mix-up rather than many problems.

### `schema/abstract-entity`

The entity is abstract and cannot be instantiated.

```
#1=IFCROOT('2O2Fr$t4X7Zf8NOew3FLOH',$,$,$);
```

Usual causes: use one of its subtypes instead.

### `schema/attribute-count`

The instance has `data.found` attributes, but the entity declares `data.expected`.

Usual causes: an exporter writing a different schema version than `FILE_SCHEMA` declares
(entities gained attributes between IFC2X3 and IFC4).

### `schema/required-null`

A required attribute is `$`.

Usual causes: an exporter that has no value for a mandatory attribute.

### `schema/omitted-unsupported`

`*` is used for an attribute that is not derived.

Usual causes: `*` is only allowed for attributes that a subtype redeclares as derived.

### `schema/derived-not-omitted`

The attribute is derived in this entity and must be written as `*`.

Usual causes: a subtype redeclares a supertype's attribute as derived (for example the inherited
attributes of `IfcGeometricRepresentationSubContext`), and the exporter wrote a value anyway.

### `schema/wrong-value-kind`

The value has the wrong kind for the declared type, e.g. a string where a number belongs.
`data.expected` is `enumeration`, `logical`, `set`, `bag`, `list`, `array`, `reference`,
`integer`, `number`, `string` or `binary`; `data.found` is the kind written.

```
#1=IFCCARTESIANPOINT(('1.0',2.,3.));
```

Usual causes: a wrong attribute order, or an exporter that writes numbers as strings.

### `schema/typed-value-name`

A typed value names a type that does not fit, e.g. `IFCIDENTIFIER('a')` where `IfcLabel` is
expected.

### `schema/typed-value-arity`

A typed value does not contain exactly one argument, e.g. `IFCLABEL('a','b')`.

### `schema/typed-value-outside-select`

Warning. A typed value such as `IFCLABEL('a')` is written where the attribute is not a SELECT;
only the inner value belongs there.

Usual causes: an exporter that wraps every value in its type.

### `schema/no-select-option`

The value matches none of the SELECT's options.

### `schema/untyped-select-value`

Warning. A SELECT attribute holds a plain value; it must name its type, e.g. `IFCLABEL('a')`
instead of `'a'`.

### `schema/enumeration-item`

The enumeration item is not one of the type's items.

```
#1=IFCWALL(...,.FOO.);
```

Usual causes: an item from another schema version, or a misspelling. Many at once on the same
attribute usually point to one exporter bug.

### `schema/too-few-items`

The aggregate has fewer items than its lower bound.

### `schema/too-many-items`

The aggregate has more items than its upper bound, e.g. four coordinates for a point.

### `schema/unresolved-reference`

The reference `#N` points to no instance in the file.

Usual causes: an instance that was deleted or never written.

### `schema/incompatible-reference`

The reference points to an instance whose entity does not fit the declared type.

Usual causes: a wrong attribute order, or an id mix-up in the exporter.

### `schema/integer-has-fraction`

An INTEGER attribute holds a number with a decimal point or an exponent, e.g. `1.5` or `2.`.

### `schema/real-without-decimal-point`

Warning. A REAL value is written without a decimal point, e.g. `2` instead of `2.`. ISO 10303-21
requires the point.

### `schema/string-too-long`

The string has more characters than the type's width allows.

### `schema/string-wrong-length`

The string must have exactly the type's fixed width, e.g. 22 characters for `IfcGloballyUniqueId`.

Usual causes: a GlobalId that is not a compressed GUID.

## Later

- Normative buildingSMART rules: code = rule id (`SPS001`, `GEM001`, `ALB001`, ...),
  href = rule page.
- WHERE rules, UNIQUE rules, INVERSE cardinality: `schema/where-rule`, `schema/unique`,
  `schema/inverse-*`?
- Variant-specific `data` (`expected`/`found`) for the remaining codes.
- `relatedInformation` for reference diagnostics.
- Per-code severity overrides and suppression in settings.
