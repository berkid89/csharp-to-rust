mod rustc;
use rustc::check_rust_with_overflow;

mod arrays;
mod attributes;
mod cli;
mod control_flow;
mod differential;
mod literals;
mod locals;
mod methods;
mod names;
mod operators;
mod types;

const ADD: &str = "pub fn add(a: f32, b: f32) -> f32 {\n    a + b\n}\n";

fn transpile(source: &str) -> Result<String, String> {
    csharp_to_rust::transpile(source).map_err(|error| error.message().to_string())
}

fn assert_compiles(name: &str, rust_source: &str) {
    check_rust(name, rust_source, None);
}

fn assert_runs(name: &str, rust_source: &str, assertions: &str) {
    check_rust(name, rust_source, Some(assertions));
}

fn check_rust(name: &str, rust_source: &str, assertions: Option<&str>) -> String {
    check_rust_with_overflow(name, rust_source, assertions, true)
}
