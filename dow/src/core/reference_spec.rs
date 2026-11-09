// FrameworkTree
// reference_spec.rs
// ├── enum InputValue
// ├── enum FieldKind
// ├── struct FieldSpec
// ├── issue_fields()
// ├── task_fields()
// ├── issue_types()
// ├── issue_severities()
// ├── task_types()
// ├── task_priorities()
// ├── task_complexities()
// ├── issue_file_required()
// ├── task_file_required()
// ├── prd_spec()
// ├── spec_spec()
// ├── brainstorm_spec()
// ├── changelog_spec()
// ├── field_values()
// ├── file_required_names()
// ├── enum EntryPoint
// ├── enum Problem
// ├── struct InputIssue
// ├── struct Contract
// ├── enum ContractKind
// ├── issue()
// ├── task()
// ├── impl Contract
// ├── fields()
// ├── id_format()
// ├── id_pattern()
// ├── style()
// ├── accepts()
// ├── field()
// ├── schema_json()
// ├── validate_input()
// ├── input_from_json()
// ├── validate_entry()
// ├── format_issues()
// ├── kind_problem()
// ├── flag_name()
// ├── join_path()
// ├── expected_kind_text()
// ├── input_text()
// ├── convert_json()
// ├── generated_json()
// ├── enum SchemaStyle
// └── field_schema_json()

// dow/src/core/
// ├── reference_spec.rs  -- Rule contracts generated at build time from
//                         references/binary/.dev-doc/*.toml and *.md
//
// The documents are parsed by dow/build.rs; this module only exposes the
// generated constants. There is no runtime document parsing or fallback.

use serde_json::Value;
use std::collections::BTreeMap;

/// Value coming from a CLI flag or JSON input before contract validation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InputValue {
    Text(String),
    Values(Vec<String>),
    Raw(String),
    Bool(bool),
}

pub type InputMap = BTreeMap<&'static str, InputValue>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldKind {
    String,
    Enum,
    Object,
    Array,
    Bool,
}

pub struct FieldSpec {
    pub name: &'static str,
    pub required: bool,
    pub file_required: bool,
    pub create: bool,
    pub update: bool,
    pub kind: FieldKind,
    pub values: &'static [&'static str],
    pub properties: &'static [&'static str],
    pub description: &'static str,
    pub hint: Option<&'static str>,
}

include!(concat!(env!("OUT_DIR"), "/reference_spec_generated.rs"));

pub fn issue_fields() -> &'static [FieldSpec] {
    ISSUE_FIELDS
}

pub fn task_fields() -> &'static [FieldSpec] {
    TASK_FIELDS
}

pub fn issue_types() -> &'static [&'static str] {
    field_values(ISSUE_FIELDS, "type")
}

pub fn issue_severities() -> &'static [&'static str] {
    field_values(ISSUE_FIELDS, "severity")
}

pub fn task_types() -> &'static [&'static str] {
    field_values(TASK_FIELDS, "type")
}

pub fn task_priorities() -> &'static [&'static str] {
    field_values(TASK_FIELDS, "priority")
}

pub fn task_complexities() -> &'static [&'static str] {
    field_values(TASK_FIELDS, "complexity")
}

/// Field names that stored entries must contain to pass file validation.
pub fn issue_file_required() -> Vec<&'static str> {
    file_required_names(ISSUE_FIELDS)
}

pub fn task_file_required() -> Vec<&'static str> {
    file_required_names(TASK_FIELDS)
}

pub fn prd_spec() -> Value {
    generated_json(PRD_JSON, "PRD")
}

pub fn spec_spec() -> Value {
    generated_json(SPEC_JSON, "SPEC")
}

pub fn brainstorm_spec() -> Value {
    generated_json(BRAINSTORM_JSON, "BRAINSTORM")
}

pub fn changelog_spec() -> Value {
    generated_json(CHANGELOG_JSON, "CHANGELOG")
}

fn field_values(fields: &'static [FieldSpec], name: &str) -> &'static [&'static str] {
    fields
        .iter()
        .find(|field| field.name == name)
        .map(|field| field.values)
        .expect("reference contract must declare the field")
}

fn file_required_names(fields: &'static [FieldSpec]) -> Vec<&'static str> {
    fields
        .iter()
        .filter(|field| field.file_required)
        .map(|field| field.name)
        .collect()
}

/// Which entry point is being validated.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum EntryPoint {
    Create,
    Update,
}

/// Contract problem for a single field or key.
pub enum Problem {
    Missing,
    Unknown(String),
    NotAccepted,
    NotAllowedValue(Vec<&'static str>),
    WrongKind(&'static str),
    EmptyScope,
}

pub struct InputIssue {
    pub field: String,
    pub problem: Problem,
}

/// Contract view over one generated reference spec.
#[derive(Clone, Copy)]
pub struct Contract {
    kind: ContractKind,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ContractKind {
    Issue,
    Task,
}

pub fn issue() -> Contract {
    Contract {
        kind: ContractKind::Issue,
    }
}

pub fn task() -> Contract {
    Contract {
        kind: ContractKind::Task,
    }
}

impl Contract {
    fn fields(&self) -> &'static [FieldSpec] {
        match self.kind {
            ContractKind::Issue => ISSUE_FIELDS,
            ContractKind::Task => TASK_FIELDS,
        }
    }

    fn id_format(&self) -> Option<&'static str> {
        match self.kind {
            ContractKind::Issue => Some(ISSUE_ID_FORMAT),
            ContractKind::Task => None,
        }
    }

    fn id_pattern(&self) -> Option<(&'static str, &'static str)> {
        match self.kind {
            ContractKind::Issue => None,
            ContractKind::Task => Some((TASK_ID_PATTERN, TASK_ID_DESCRIPTION)),
        }
    }

    fn style(&self) -> SchemaStyle {
        match self.kind {
            ContractKind::Issue => SchemaStyle::Issue,
            ContractKind::Task => SchemaStyle::Task,
        }
    }

    fn accepts(&self, field: &FieldSpec, mode: EntryPoint) -> bool {
        match mode {
            EntryPoint::Create => field.create,
            EntryPoint::Update => field.update,
        }
    }

    /// Look up a field by name in this contract.
    pub fn field(&self, name: &str) -> Option<&'static FieldSpec> {
        self.fields().iter().find(|field| field.name == name)
    }

    /// Build the `dow issue schema` / `dow task schema` payload.
    pub fn schema_json(&self) -> Value {
        use serde_json::json;

        if self.kind == ContractKind::Issue {
            let fields: Vec<Value> = self
                .fields()
                .iter()
                .map(|field| field_schema_json(field, self.style()))
                .collect();
            return json!({
                "fields": fields,
                "id_format": self.id_format().unwrap_or_default(),
            });
        }

        let mut fields = serde_json::Map::new();
        if let Some((pattern, description)) = self.id_pattern() {
            fields.insert(
                "id".to_string(),
                json!({ "type": "string", "pattern": pattern, "description": description }),
            );
        }
        for field in self.fields() {
            fields.insert(
                field.name.to_string(),
                field_schema_json(field, self.style()),
            );
        }
        json!({ "fields": fields })
    }

    /// Validate a CLI/JSON input map for the given entry point.
    pub fn validate_input(&self, input: &InputMap, mode: EntryPoint) -> Vec<InputIssue> {
        let mut issues = Vec::new();
        for (name, _) in input {
            if !self.fields().iter().any(|field| field.name == *name) {
                issues.push(InputIssue {
                    field: name.clone().to_string(),
                    problem: Problem::Unknown(name.to_string()),
                });
            }
        }
        for field in self.fields() {
            if !self.accepts(field, mode) {
                if input.contains_key(field.name) {
                    issues.push(InputIssue {
                        field: field.name.to_string(),
                        problem: Problem::NotAccepted,
                    });
                }
                continue;
            }
            let value = input.get(field.name);
            if value.is_none() {
                if mode == EntryPoint::Create && field.required {
                    issues.push(InputIssue {
                        field: field.name.to_string(),
                        problem: Problem::Missing,
                    });
                }
                continue;
            }
            if let Some(problem) = self.kind_problem(field, value.unwrap()) {
                issues.push(InputIssue {
                    field: field.name.to_string(),
                    problem,
                });
            }
        }
        issues
    }

    /// Convert a JSON object into an input map, reporting contract problems.
    pub fn input_from_json(
        &self,
        object: &serde_json::Map<String, Value>,
        mode: EntryPoint,
    ) -> (InputMap, Vec<InputIssue>) {
        let mut input: InputMap = BTreeMap::new();
        let mut issues = Vec::new();

        for (key, value) in object {
            let Some(field) = self.fields().iter().find(|field| field.name == key) else {
                issues.push(InputIssue {
                    field: key.clone(),
                    problem: Problem::Unknown(key.clone()),
                });
                continue;
            };
            if !self.accepts(field, mode) {
                issues.push(InputIssue {
                    field: field.name.to_string(),
                    problem: Problem::NotAccepted,
                });
                continue;
            }
            match convert_json(field, value) {
                Ok(converted) => {
                    input.insert(field.name, converted);
                }
                Err(problem) => issues.push(InputIssue {
                    field: field.name.to_string(),
                    problem,
                }),
            }
        }

        (input, issues)
    }

    /// Validate a stored entry's field map (doctor / iterate checks).
    pub fn validate_entry(&self, entry: &InputMap) -> Vec<InputIssue> {
        let mut issues = Vec::new();
        for field in self.fields().iter().filter(|field| field.file_required) {
            match entry.get(field.name) {
                None => issues.push(InputIssue {
                    field: field.name.to_string(),
                    problem: Problem::Missing,
                }),
                Some(value) => {
                    if let Some(problem) = self.kind_problem(field, value) {
                        issues.push(InputIssue {
                            field: field.name.to_string(),
                            problem,
                        });
                    }
                }
            }
        }
        issues
    }

    /// Format contract problems into the messages shown to users.
    pub fn format_issues(
        &self,
        command: &str,
        path: &str,
        input: &InputMap,
        issues: &[InputIssue],
    ) -> Vec<String> {
        issues
            .iter()
            .map(|issue| {
                let label = if path.is_empty() {
                    flag_name(&issue.field)
                } else {
                    join_path(path, &issue.field)
                };
                match &issue.problem {
                    Problem::Missing => {
                        let expected = self
                            .field(&issue.field)
                            .map(|field| expected_kind_text(field.kind))
                            .unwrap_or("a value");
                        format!(
                            "{} is required (JSON: {}; expected {})",
                            label,
                            join_path(path, &issue.field),
                            expected
                        )
                    }
                    Problem::Unknown(key) => {
                        format!("{}: unknown field '{}'", label, key)
                    }
                    Problem::NotAccepted => {
                        if issue.field == "fix" {
                            let noun = if command == "issue" { "issue" } else { "task" };
                            format!(
                                "{}: fix is not accepted when creating the entry; resolve the {} first, then run 'dow {} update <id> --fix \"...\"' to record the resolution, and finally run 'dow {} close <id>'",
                                label, noun, command, command
                            )
                        } else {
                            format!("{}: field is not accepted here", label)
                        }
                    }
                    Problem::NotAllowedValue(allowed) => {
                        let hint = self
                            .field(&issue.field)
                            .and_then(|field| field.hint)
                            .map(|hint| format!("; {}", hint))
                            .unwrap_or_default();
                        format!(
                            "{}: Invalid {} '{}'; allowed: {}{}",
                            label,
                            issue.field,
                            input_text(input, &issue.field),
                            allowed.join("/"),
                            hint
                        )
                    }
                    Problem::WrongKind(expected) => format!("{}: expected {}", label, expected),
                    Problem::EmptyScope => format!(
                        "{}: at least one non-empty files.create or files.modify path is required",
                        label
                    ),
                }
            })
            .collect()
    }

    fn kind_problem(&self, field: &FieldSpec, value: &InputValue) -> Option<Problem> {
        match (field.kind, value) {
            (FieldKind::Enum, InputValue::Text(text)) => {
                if field.values.contains(&text.as_str()) {
                    None
                } else {
                    Some(Problem::NotAllowedValue(field.values.to_vec()))
                }
            }
            (FieldKind::String, InputValue::Text(_)) => None,
            (FieldKind::Array, InputValue::Values(_)) => None,
            (FieldKind::Bool, InputValue::Bool(_)) => None,
            (FieldKind::Object, InputValue::Raw(raw)) => match serde_json::from_str::<Value>(raw) {
                Ok(Value::Object(object)) => {
                    let has_scope = field.properties.iter().any(|property| {
                        object
                            .get(*property)
                            .and_then(Value::as_array)
                            .is_some_and(|values| !values.is_empty())
                    });
                    if has_scope {
                        None
                    } else {
                        Some(Problem::EmptyScope)
                    }
                }
                _ => Some(Problem::WrongKind("a JSON object")),
            },
            (kind, _) => Some(Problem::WrongKind(match kind {
                FieldKind::Enum | FieldKind::String => "a string",
                FieldKind::Array => "a string list",
                FieldKind::Object => "a JSON object",
                FieldKind::Bool => "a boolean",
            })),
        }
    }
}

fn flag_name(field: &str) -> String {
    format!("--{}", field.replace('_', "-"))
}

fn join_path(path: &str, field: &str) -> String {
    if path.is_empty() {
        field.to_string()
    } else {
        format!("{}.{}", path, field)
    }
}

fn expected_kind_text(kind: FieldKind) -> &'static str {
    match kind {
        FieldKind::String | FieldKind::Enum => "a string",
        FieldKind::Array => "a string list",
        FieldKind::Object => "a JSON object",
        FieldKind::Bool => "a boolean",
    }
}

fn input_text(input: &InputMap, field: &str) -> String {
    match input.get(field) {
        Some(InputValue::Text(value)) => value.clone(),
        Some(InputValue::Values(values)) => values.join(", "),
        Some(InputValue::Raw(raw)) => raw.clone(),
        Some(InputValue::Bool(value)) => value.to_string(),
        None => String::new(),
    }
}

fn convert_json(field: &FieldSpec, value: &Value) -> Result<InputValue, Problem> {    match field.kind {
        FieldKind::String | FieldKind::Enum => value
            .as_str()
            .map(|text| InputValue::Text(text.to_string()))
            .ok_or(Problem::WrongKind("a string")),
        FieldKind::Array => {
            let Some(values) = value.as_array() else {
                return Err(Problem::WrongKind("a string list"));
            };
            let mut out = Vec::new();
            for item in values {
                let Some(text) = item.as_str() else {
                    return Err(Problem::WrongKind("a string list"));
                };
                out.push(text.to_string());
            }
            Ok(InputValue::Values(out))
        }
        FieldKind::Bool => value
            .as_bool()
            .map(InputValue::Bool)
            .ok_or(Problem::WrongKind("a boolean")),
        FieldKind::Object => {
            if !value.is_object() {
                return Err(Problem::WrongKind("a JSON object"));
            }
            Ok(InputValue::Raw(value.to_string()))
        }
    }
}

fn generated_json(source: &'static str, label: &str) -> Value {
    serde_json::from_str(source)
        .unwrap_or_else(|error| panic!("generated {} spec JSON is invalid: {}", label, error))
}

/// Which document a schema JSON is rendered for; keep the two existing shapes.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SchemaStyle {
    Issue,
    Task,
}

/// Render a field into the schema JSON shape used by the CLI commands.
pub fn field_schema_json(field: &FieldSpec, style: SchemaStyle) -> Value {
    use serde_json::json;

    let type_name = match field.kind {
        FieldKind::String => "string",
        FieldKind::Enum => match style {
            SchemaStyle::Issue => "enum",
            SchemaStyle::Task => "string",
        },
        FieldKind::Object => "object",
        FieldKind::Array => "array",
        FieldKind::Bool => "boolean",
    };

    let mut object = serde_json::Map::new();
    if style == SchemaStyle::Issue {
        object.insert("name".to_string(), json!(field.name));
    }
    object.insert("type".to_string(), json!(type_name));
    object.insert("required".to_string(), json!(field.required));
    if field.kind == FieldKind::Enum && !field.values.is_empty() {
        let key = match style {
            SchemaStyle::Issue => "valid_values",
            SchemaStyle::Task => "enum",
        };
        object.insert(key.to_string(), json!(field.values));
    }
    if field.kind == FieldKind::Array {
        object.insert("items".to_string(), json!("string"));
    }
    if field.kind == FieldKind::Object && !field.properties.is_empty() {
        object.insert("at_least_one".to_string(), json!(field.properties));
        let mut properties = serde_json::Map::new();
        for name in field.properties {
            properties.insert(
                name.to_string(),
                json!({ "type": "array", "items": "string" }),
            );
        }
        object.insert("properties".to_string(), Value::Object(properties));
    }
    object.insert("description".to_string(), json!(field.description));
    Value::Object(object)
}