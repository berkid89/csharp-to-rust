use crate::Error;
use std::collections::HashSet;
use std::fmt::Write;

use tree_sitter::Node;

use crate::PrimitiveType;
use crate::check::{
    Flow, Scope, check_effect, check_expression, check_statements, location, node_text,
    only_significant_child, significant_children,
};
use crate::features::attributes::method_attributes;
use crate::features::calls::{Table, Target, reject_cycles};
use crate::features::names::rust_name;
use crate::features::types::{coerce, map_type};
use crate::ir::{Method, Parameter, Program, Statement};

pub(crate) fn single_class(root: Node) -> Result<Node, Error> {
    let mut classes = Vec::new();
    for child in significant_children(root) {
        match child.kind() {
            "class_declaration" => classes.push(child),
            "namespace_declaration" | "file_scoped_namespace_declaration" => {
                return Err(Error::unsupported(
                    child,
                    "namespaces are not supported; pass one class with one public static method"
                        .to_string(),
                ));
            }
            "using_directive" => {
                return Err(Error::unsupported(child, "using directives are not supported; pass one class with one public static method"
                        .to_string()));
            }
            other => {
                return Err(Error::unsupported(
                    child,
                    format!(
                        "unsupported top-level item '{other}' at {}",
                        location(child)
                    ),
                ));
            }
        }
    }

    match classes.as_slice() {
        [class] => {
            reject_extra_class_syntax(*class)?;
            Ok(*class)
        }
        [] => Err(
            "expected one class with one public static method, found no class"
                .to_string()
                .into(),
        ),
        _ => Err(format!("expected one class, found {}", classes.len()).into()),
    }
}

pub(crate) fn reject_extra_class_syntax(class: Node) -> Result<(), Error> {
    for child in significant_children(class) {
        match child.kind() {
            "modifier" | "identifier" | "declaration_list" => {}
            "attribute_list" => {
                return Err(Error::unsupported(
                    child,
                    format!(
                        "attributes on classes are not supported at {}",
                        location(child)
                    ),
                ));
            }
            "type_parameter_list" | "type_parameter_constraints_clause" => {
                return Err(Error::unsupported(
                    child,
                    format!("generic classes are not supported at {}", location(child)),
                ));
            }
            "base_list" => {
                return Err(Error::unsupported(
                    child,
                    format!("base classes are not supported at {}", location(child)),
                ));
            }
            "parameter_list" => {
                return Err(Error::unsupported(
                    child,
                    format!(
                        "primary constructors are not supported at {}",
                        location(child)
                    ),
                ));
            }
            other => {
                return Err(Error::unsupported(
                    child,
                    format!("unsupported class syntax '{other}' at {}", location(child)),
                ));
            }
        }
    }
    Ok(())
}

fn declarations(class: Node, single: bool) -> Result<Vec<Node>, Error> {
    let body = class.child_by_field_name("body").ok_or_else(|| {
        "expected one public static method, but the class has no body".to_string()
    })?;

    let limit = if single {
        "only one method is supported"
    } else {
        "only methods are supported"
    };
    let mut methods = Vec::new();
    for member in significant_children(body) {
        match member.kind() {
            "method_declaration" => methods.push(member),
            other => {
                return Err(Error::unsupported(
                    member,
                    format!(
                        "unsupported member '{other}' at {}; {limit}",
                        location(member)
                    ),
                ));
            }
        }
    }

    Ok(methods)
}

pub(crate) fn single_method(class: Node) -> Result<Node, Error> {
    let methods = declarations(class, true)?;
    match methods.as_slice() {
        [method] => Ok(*method),
        _ => Err(format!("expected exactly one method, found {}", methods.len()).into()),
    }
}

pub(crate) fn check_method(method: Node, source: &str) -> Result<Method, Error> {
    Ok(check_body(signature(method, source)?, source)?.0)
}

pub(crate) fn check_methods(class: Node, source: &str) -> Result<Program, Error> {
    let class_name = node_text(
        class
            .child_by_field_name("name")
            .ok_or_else(|| "missing class name".to_string())?,
        source,
    );
    let nodes = declarations(class, false)?;
    if nodes.is_empty() {
        return Err("expected at least one public static method"
            .to_string()
            .into());
    }
    let mut names = HashSet::new();
    let mut used = HashSet::new();
    let mut signatures = Vec::new();
    for node in nodes {
        reject_duplicate_modifiers(node, source)?;
        let mut sig = signature(node, source)?;
        if sig.csharp_name == class_name.trim_start_matches('@') {
            return Err(Error::unsupported(
                node,
                format!("method cannot have its class name at {}", location(node)),
            ));
        }
        if !names.insert(sig.csharp_name.clone()) {
            return Err(Error::unsupported(
                node,
                format!(
                    "duplicate or overloaded method '{}' at {}",
                    sig.csharp_name,
                    location(node)
                ),
            ));
        }
        let base = sig.rust_name.clone();
        let mut suffix = 2;
        while !used.insert(sig.rust_name.clone()) {
            sig.rust_name = format!("{base}_{suffix}");
            suffix += 1;
        }
        signatures.push(sig);
    }
    let table = std::rc::Rc::new(
        signatures
            .iter()
            .enumerate()
            .map(|(index, sig)| {
                (
                    sig.csharp_name.clone(),
                    Target {
                        index,
                        rust_name: sig.rust_name.clone(),
                        parameters: sig
                            .parameters
                            .iter()
                            .map(Parameter::primitive_type)
                            .collect(),
                        result: sig.return_type,
                    },
                )
            })
            .collect::<Table>(),
    );
    let mut methods = Vec::with_capacity(signatures.len());
    let mut edges = Vec::with_capacity(signatures.len());
    for mut sig in signatures {
        sig.scope.calls.table = table.clone();
        let (method, targets) = check_body(sig, source)?;
        methods.push(method);
        edges.push(targets);
    }
    reject_cycles(&edges, class)?;
    Ok(Program {
        class_name: class_name.to_owned(),
        methods,
    })
}

struct Signature<'tree, 'src> {
    csharp_name: String,
    rust_name: String,
    parameters: Vec<Parameter>,
    attributes: Vec<String>,
    return_type: PrimitiveType,
    scope: Scope<'src>,
    body: Node<'tree>,
}

fn signature<'tree, 'src>(
    method: Node<'tree>,
    source: &'src str,
) -> Result<Signature<'tree, 'src>, Error> {
    require_public_static(method, source)?;
    reject_method_extras(method)?;

    let attributes = method_attributes(method, source)?;
    let returns = method
        .child_by_field_name("returns")
        .ok_or_else(|| "method is missing a return type".to_string())?;
    let return_type = if node_text(returns, source) == "void" {
        PrimitiveType::Unit
    } else {
        map_type(returns, source)?
    };
    let csharp_name = node_text(
        method
            .child_by_field_name("name")
            .ok_or_else(|| "method is missing a name".to_string())?,
        source,
    )
    .to_string();
    let rust_name = rust_name(&csharp_name, "method")?;
    let mut scope = Scope::new();
    let parameters = parameters(method, source, &mut scope)?;
    let body = method_body(method)?;
    Ok(Signature {
        csharp_name,
        rust_name,
        parameters,
        attributes,
        return_type,
        scope,
        body,
    })
}

fn check_body<'src>(
    sig: Signature<'_, 'src>,
    source: &'src str,
) -> Result<(Method, HashSet<usize>), Error> {
    let Signature {
        csharp_name,
        rust_name,
        mut parameters,
        attributes,
        return_type,
        mut scope,
        body,
    } = sig;
    let (statements, needs_mut) = check_method_body(body, source, &mut scope, return_type)?;
    for parameter in &mut parameters {
        parameter.mutable = needs_mut.contains(&parameter.rust_name);
    }

    Ok((
        Method {
            csharp_name,
            rust_name,
            parameters,
            return_type,
            attributes,
            body: statements,
        },
        scope.calls.targets.into_inner(),
    ))
}

pub(crate) fn check_method_body<'src>(
    body: Node,
    source: &'src str,
    scope: &mut Scope<'src>,
    return_type: PrimitiveType,
) -> Result<(Vec<Statement>, HashSet<String>), Error> {
    let mut needs_mut = HashSet::new();
    let mut flow = Flow::with_parameters(scope);
    let statements = if body.kind() == "arrow_expression_clause" {
        check_expression_body(body, source, scope, &mut needs_mut, return_type)?
    } else {
        let statements =
            check_statements(body, source, scope, return_type, &mut flow, &mut needs_mut)?;
        if return_type != PrimitiveType::Unit && !statements.iter().any(Statement::always_returns) {
            return Err(format!(
                "method does not return a value on every path at {}",
                location(body)
            )
            .into());
        }
        statements
    };
    Ok((statements, needs_mut))
}

pub(crate) fn method_body(method: Node) -> Result<Node, Error> {
    let body = method
        .child_by_field_name("body")
        .ok_or_else(|| "method must contain a body".to_string())?;
    if body.kind() != "block" && body.kind() != "arrow_expression_clause" {
        return Err(Error::unsupported(
            body,
            format!(
                "unsupported method body '{}' at {}",
                body.kind(),
                location(body)
            ),
        ));
    }
    Ok(body)
}
pub(crate) fn require_public_static(method: Node, source: &str) -> Result<(), Error> {
    let mut is_public = false;
    let mut is_static = false;
    for child in significant_children(method) {
        if child.kind() != "modifier" {
            continue;
        }
        match node_text(child, source) {
            "public" => is_public = true,
            "static" => is_static = true,
            other => {
                return Err(Error::unsupported(
                    child,
                    format!("unsupported modifier '{other}' at {}", location(child)),
                ));
            }
        }
    }
    if is_public && is_static {
        Ok(())
    } else {
        Err(Error::unsupported(
            method,
            format!("method must be public and static at {}", location(method)),
        ))
    }
}

pub(crate) fn reject_method_extras(method: Node) -> Result<(), Error> {
    for child in significant_children(method) {
        match child.kind() {
            "attribute_list"
            | "modifier"
            | "predefined_type"
            | "identifier"
            | "parameter_list"
            | "block"
            | "arrow_expression_clause"
            | "type" => {}
            "type_parameter_list" | "type_parameter_constraints_clause" => {
                return Err(Error::unsupported(
                    child,
                    format!("generic methods are not supported at {}", location(child)),
                ));
            }
            "explicit_interface_specifier" => {
                return Err(Error::unsupported(
                    child,
                    format!(
                        "explicit interface methods are not supported at {}",
                        location(child)
                    ),
                ));
            }
            other => {
                return Err(Error::unsupported(
                    child,
                    format!("unsupported method syntax '{other}' at {}", location(child)),
                ));
            }
        }
    }
    Ok(())
}

pub(crate) fn parameters<'src>(
    method: Node,
    source: &'src str,
    scope: &mut Scope<'src>,
) -> Result<Vec<Parameter>, Error> {
    let mut parameters = Vec::new();
    for node in parameter_nodes(method)? {
        let (name_node, ty) = parameter_parts(node, source)?;
        let primitive_type = map_type(ty, source)?;
        let csharp_name = node_text(name_node, source);
        let rust_name = scope.declare(csharp_name, primitive_type, "parameter", name_node)?;
        parameters.push(Parameter {
            csharp_name: csharp_name.to_string(),
            rust_name,
            primitive_type,
            mutable: false,
        });
    }
    Ok(parameters)
}

pub(crate) fn parameter_nodes(method: Node) -> Result<Vec<Node>, Error> {
    let list = method
        .child_by_field_name("parameters")
        .ok_or_else(|| "method is missing a parameter list".to_string())?;

    Ok(significant_children(list))
}

pub(crate) fn parameter_parts<'tree>(
    node: Node<'tree>,
    source: &str,
) -> Result<(Node<'tree>, Node<'tree>), Error> {
    if node.kind() != "parameter" {
        return Err(Error::unsupported(
            node,
            format!(
                "unsupported parameter syntax '{}' at {}",
                node_text(node, source).trim(),
                location(node)
            ),
        ));
    }
    for child in significant_children(node) {
        match child.kind() {
            "type" | "predefined_type" | "identifier" | "array_type" | "nullable_type"
            | "qualified_name" | "generic_name" | "tuple_type" | "pointer_type"
            | "implicit_type" => {}
            "modifier" => {
                return Err(Error::unsupported(
                    child,
                    format!(
                        "unsupported parameter modifier '{}' at {}",
                        node_text(child, source),
                        location(child)
                    ),
                ));
            }
            "attribute_list" => {
                return Err(Error::unsupported(
                    child,
                    format!(
                        "parameter attributes are not supported at {}",
                        location(child)
                    ),
                ));
            }
            "expression" | "binary_expression" | "literal" | "integer_literal" | "real_literal"
            | "boolean_literal" => {
                return Err(Error::unsupported(
                    child,
                    format!(
                        "default parameter values are not supported at {}",
                        location(child)
                    ),
                ));
            }
            other => {
                return Err(Error::unsupported(
                    child,
                    format!(
                        "unsupported parameter syntax '{other}' at {}",
                        location(child)
                    ),
                ));
            }
        }
    }

    let name_node = node
        .child_by_field_name("name")
        .ok_or_else(|| format!("parameter is missing a name at {}", location(node)))?;
    let ty = node
        .child_by_field_name("type")
        .ok_or_else(|| format!("parameter is missing a type at {}", location(node)))?;
    Ok((name_node, ty))
}

pub(crate) fn reject_duplicate_modifiers(node: Node, source: &str) -> Result<(), Error> {
    let mut modifiers = HashSet::new();
    for modifier in significant_children(node)
        .into_iter()
        .filter(|n| n.kind() == "modifier")
    {
        if !modifiers.insert(node_text(modifier, source)) {
            return Err(Error::unsupported(
                modifier,
                format!("duplicate modifier at {}", location(modifier)),
            ));
        }
    }
    Ok(())
}

pub(crate) fn check_expression_body<'src>(
    body: Node,
    source: &'src str,
    scope: &Scope<'src>,
    needs_mut: &mut HashSet<String>,
    return_type: PrimitiveType,
) -> Result<Vec<Statement>, Error> {
    let expression = only_significant_child(body)?;
    if return_type == PrimitiveType::Unit {
        return Ok(vec![check_effect(
            expression,
            source,
            scope,
            &mut Flow::with_parameters(scope),
            needs_mut,
        )?]);
    }
    let checked = check_expression(
        expression,
        source,
        scope,
        Flow::with_parameters(scope),
        needs_mut,
    )?;
    Ok(vec![Statement::Return(coerce(
        checked.expr,
        return_type,
        expression,
    )?)])
}

pub(crate) fn write_signature(method: &Method) -> String {
    let mut out = format!("pub fn {}(", method.rust_name);
    for (index, parameter) in method.parameters.iter().enumerate() {
        if index > 0 {
            out.push_str(", ");
        }
        let binding = if parameter.mutable { "mut " } else { "" };
        write!(
            out,
            "{binding}{}: {}",
            parameter.rust_name,
            parameter.primitive_type.rust()
        )
        .unwrap();
    }
    writeln!(out, ") -> {} {{", method.return_type.rust()).unwrap();
    out
}

use super::{Feature, accept, reject, row};

pub(crate) const ROWS: &[Feature] = &[
    row(
        "one public static method",
        "The class is a C# wrapper and is not emitted.",
        &[],
        &[accept(
            "public class Box { public static int Id(int value) { return value; } }",
        )],
    ),
    row(
        "expression-bodied methods",
        "The expression is checked against the return type and emitted like a return.",
        &[],
        &[accept(
            "public class Box { public static int Add(int a, int b) => a + b; }",
        )],
    ),
    row(
        "multiple methods",
        "The program API emits distinct public static methods in source order. Rust name collisions receive numeric suffixes starting at _2. Overloads are refused. The CLI and single-method APIs require exactly one method.",
        &[],
        &[
            reject(
                "public class Box { public static int A(int x) => x; public static bool A(bool x) => x; }",
            ),
            accept(
                "public class Box { public static int A(int value) { return value; } public static int B(int value) { return value; } }",
            ),
        ],
    ),
    row(
        "namespaces",
        "A namespace around the class is refused.",
        &[],
        &[reject(
            "namespace Example { public class Box { public static int Id(int value) { return value; } } }",
        )],
    ),
    row(
        "using directives",
        "A `using` directive is refused.",
        &[],
        &[reject(
            "using System; public class Box { public static int Id(int value) { return value; } }",
        )],
    ),
    row(
        "properties",
        "A property is refused.",
        &[],
        &[reject(
            "public class Box { public int Value { get; set; } }",
        )],
    ),
    row(
        "constructors",
        "A constructor is refused.",
        &[],
        &[reject("public class Box { public Box(int value) { } }")],
    ),
    row(
        "inheritance",
        "A base class list is refused.",
        &[],
        &[reject(
            "public class Box : System.Object { public static int Id() { return 1; } }",
        )],
    ),
    row(
        "async and await",
        "`async` methods and `await` expressions are refused.",
        &[],
        &[
            reject(
                "public class Box { public static async System.Threading.Tasks.Task<int> Id(int value) { return value; } }",
            ),
            reject(
                "public class Box { public static async System.Threading.Tasks.Task<int> Id(int value) { return await System.Threading.Tasks.Task.FromResult(value); } }",
            ),
        ],
    ),
    row(
        "multiple source files",
        "One source string must contain one class. A second class is refused.",
        &[],
        &[reject(
            "public class A { public static int Id() { return 1; } } public class B { public static int Id() { return 2; } }",
        )],
    ),
];
