# IFC-Language-Server Requirements

**For Human Developers:** Reference this file in your agent instructions (`AGENTS.md`, `.claude/`, etc.)

## Scope

### Included Support for IFC Schema Versions:

See [IFC Schema Specifications](https://technical.buildingsmart.org/standards/ifc/ifc-schema-specifications/):
- IFC 2.3.0.1  
  https://standards.buildingsmart.org/IFC/RELEASE/IFC2x3/TC1/EXPRESS/IFC2X3_TC1.exp
- IFC 4.0.2.1  
  https://standards.buildingsmart.org/IFC/RELEASE/IFC4/ADD2_TC1/EXPRESS/IFC4.exp
- IFC 4.3.2.0  
  https://standards.buildingsmart.org/IFC/RELEASE/IFC4_3/HTML/IFC4X3_ADD2.exp

For these officially supported versions:

- the repository should not store local EXPRESS files
- the official EXPRESS definitions should be fetched at compile time
- the fetched EXPRESS source should be embedded into the binary
- language-server startup and restart should not require network access to load official schemas

## Features

### Hover

#### Entity Definition Hover

Hovering over an entity definition such as `IFCWALL` should display documentation for that entity.

Preferably, the hover should include:

- a short description of the entity
- a list or table of attributes, including:
  name, type, and description
- a link to the official web documentation for the entity

#### Entity ID Hover

Hovering over an entity id such as `#1234` should display a preview of the line in the file where that entity is defined.

#### Derived Attribute Hover

Hovering over an omitted value (`*`) should provide derived-value information only for the IFC cases represented in STEP instance arguments:

- `IfcSIUnit.Dimensions`, resolved from `Name`
- inherited `IfcGeometricRepresentationSubContext` attributes, resolved from `ParentContext`

General EXPRESS `DERIVE` evaluation and hover information for other omitted values are out of scope.

### Go to Definition

When a user invokes Go to Definition, for example through an editor context menu or keyboard shortcut, the language server should:

- identify the IFC entity reference at the cursor position, such as `#123`
- resolve that reference to its corresponding entity definition within the same document
- return the precise target location, including URI and range

### Related Entity Navigation

The language server should provide code actions to jump between an entity and the entities it is
connected to through a relationship, for the entity at the cursor position:

- containing spatial structure and contained elements (`IfcRelContainedInSpatialStructure`)
- aggregation parent and parts (`IfcRelAggregates`)
- host element and opening (`IfcRelVoidsElement`)
- opening and filling element (`IfcRelFillsElement`)

Resolution should be scoped to the entity under the cursor so cost does not grow with file size.
The jump is delivered through `workspace/executeCommand` and `window/showDocument`; clients that do
not support `window/showDocument` will show the actions without the jump taking effect.

### Call Hierarchy

The language server should expose references between entity instances through the LSP call
hierarchy (`textDocument/prepareCallHierarchy`, `callHierarchy/incomingCalls`,
`callHierarchy/outgoingCalls`), for the instance at the cursor position:

- incoming calls: the instances that reference the instance
- outgoing calls: the instances the instance references
- relationship instances are ordinary intermediate nodes, so a wall leads to its
  `IfcRelContainedInSpatialStructure` and on to the storey
- items name the referring attributes and are labelled with `Name`, or else `GlobalId`, when the
  schema places them

Incoming calls should list at most 1000 instances, followed by one item that counts the references
left out. For the current scope, this should be limited to a single document.

### Find References

The language server should implement find references functionality for IFC symbols.

The instance's definition should be included only when the client asks for it with `includeDeclaration`.

For the current scope, this should be limited to a single document. Cross-file indexing is not required.

### Document Highlight

The language server should implement document highlight functionality for local IFC STEP ids.

When the cursor is on a local id such as `#123`, the server should return all same-document
occurrences of that id, including the definition token and reference tokens.

Cross-file highlights are out of scope.

### Signature Help

The language server should provide signature help for IFC entity parameter lists.

When the cursor is inside a STEP entity instance argument list, the server should:

- identify the selected IFC entity, such as `IFCWALL`
- show the entity parameter signature from the selected schema docs
- highlight the active parameter based on the cursor position
- include concise parameter metadata where available, such as type information and optionality

Signature help should not require the statement index.

### Inlay Hints

The language server should label positional STEP entity arguments with schema attribute names.
Hints should be range-scoped, include inherited attributes, and remain available without the
statement index.

### IFC Boilerplate

The language server should provide minimal IFC STEP boilerplate for new documents.

Boilerplate should be available through:

- completions for `!ifc`, `!!ifc`, and `!!!ifc`
- code actions on empty or whitespace-only documents

Generated boilerplate should target the current default schema. Direct generation for older schema
versions is out of scope.

### Completions

The language server should provide lightweight IFC STEP completions for:

- the next instance definition prefix (`#<maximum id + 1>=`) on an empty line
- entity names from the selected built-in or custom EXPRESS schema, expanding to complete entity
  construction snippets when the client supports snippets
- fresh quoted IFC-compressed GUIDs for `IfcGloballyUniqueId` attributes
- enumeration values from the selected schema
- same-document entity references filtered to schema-compatible target types
- aggregate value scaffolds whose initial shape follows the schema's lower bounds

Entity construction snippets should generate GUID arguments, preserve omitted arguments as `*`,
make optional arguments editable with `$` defaults, scaffold required aggregate arguments, and include
the closing semicolon. Accepting an entity construction snippet should request parameter hints so the
entity signature remains visible while editing its placeholders. Completion items should expose entity
documentation and a preview of referenced instances. Documentation should be resolved lazily when the
client supports completion-item resolve, with eager documentation as a compatibility fallback.

Schema-aware argument completions should trigger after `(`, `,`, `#`, and `.`, remain available without
the statement index, and replace only an empty or partially typed value. On an otherwise empty
line, `#` should instead complete the next instance definition prefix without adding whitespace.
Compatible-reference results should be capped at 100 items and marked incomplete when more matches
exist, allowing the client to request a narrower result as the user types.
General punctuation completion is out of scope.

### Semantic Tokens

The language server should provide range-based semantic tokens for IFC STEP syntax highlighting.

Semantic tokens should:

- be disabled by default: in their current form they mark only lexical categories, which every supported editor already colours with its own grammar or syntax file
- be configurable through `initializationOptions.semanticTokensEnabled`
- remain available without the statement index
- support large files through range requests rather than requiring full-document tokenization

### Large IFC Files

The language server should remain usable for large IFC files without retaining a statement index for every open document.
Every feature, including schema diagnostics and derived `*` hover, stays available for files under 4 GiB (the statement index stores 32-bit offsets); a larger file gets one syntax diagnostic saying so.

### Schema Diagnostics

The LS should provide schema-aware diagnostics for things like:

- Datatype checking (e.g., a reference points to IFCOWNERHITORY, even though it should point to an IFCWALL)
- Unsupported IfcVersions (e.g. display message to user)
- Entity Schema Compliance (e.g., IFCALIGNMENT is not part of IFC2x3)

Appropriate user-facing information (underlining, hover text) is part of the diagnostics.

Every diagnostic carries `source` `"ifc"`, a stable `code`, a `codeDescription` link to the code's
documentation and structured `data` (e.g. instance id, entity and attribute), so clients can group
and filter diagnostics without parsing messages. A code is never renamed or reused once shipped.
The codes are listed in [diagnostic-codes.md](diagnostic-codes.md).

### Custom EXPRESS Schemas

Next to the built-in support for the three major versions of IFC, the user should be able to add support for more schema versions via EXPRESS definition files. This functionality is exposed via the `initializationOptions`. Both forcing a specific schema (`overwriteExpSchemaWithLocal`) and adding to the existing list of schemas (`addLocalSchemaToSelection`) are supported. Examples Configuration:

```json
{
  "overwriteExpSchemaWithLocal": "/Users/alice/dev/express/IFC4x2.exp",
  "addLocalSchemaToSelection": [
    "/Users/alice/dev/express/IFC4x1.exp",
    "/Users/alice/dev/express/custom-schemas"
  ]
}
```
