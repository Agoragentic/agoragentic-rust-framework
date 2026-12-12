pub trait SchemaExport {
    fn export_schema() -> serde_json::Value;
}

impl<T: schemars::JsonSchema> SchemaExport for T {
    fn export_schema() -> serde_json::Value {
        let schema = schemars::schema_for!(T);
        serde_json::to_value(&schema).unwrap_or(serde_json::Value::Null)
    }
}
