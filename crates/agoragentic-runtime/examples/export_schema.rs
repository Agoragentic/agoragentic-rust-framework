fn main() -> Result<(), Box<dyn std::error::Error>> {
    let schema = agoragentic_runtime::framework_schema_json();
    println!("{}", serde_json::to_string_pretty(&schema)?);
    Ok(())
}
