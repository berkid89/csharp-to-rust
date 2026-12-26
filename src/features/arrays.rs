use std::fmt::Write;
use tree_sitter::Node;

use crate::check::{concrete, location, node_text, significant_children};
use crate::features::attributes::method_attributes;
use crate::features::method::{
    method_body, parameter_nodes, parameter_parts, reject_duplicate_modifiers,
    reject_method_extras, require_public_static, single_class, single_method,
};
use crate::features::names::{rust_name, unique_name};
use crate::features::types::{expect_type, map_type};
use crate::ir::{ArrayBody, ArrayMethod, ArrayParameter, ParameterKind};
use crate::{Error, PrimitiveType};

fn kind(node: Node, source: &str) -> Result<ParameterKind, Error> {
    let node = concrete(node);
    if node.kind() != "array_type" {
        return map_type(node, source).map(ParameterKind::Scalar);
    }
    let bad = || {
        Error::unsupported(
            node,
            format!(
                "expected a one-dimensional scalar array at {}",
                location(node)
            ),
        )
    };
    let children = significant_children(node);
    let [element, rank] = children.as_slice() else {
        return Err(bad());
    };
    let mut cursor = rank.walk();
    if rank.kind() != "array_rank_specifier"
        || !rank
            .children(&mut cursor)
            .filter(|n| !n.is_extra())
            .map(|n| n.kind())
            .eq(["[", "]"])
    {
        return Err(bad());
    }
    map_type(*element, source).map(ParameterKind::ReadOnlyArray)
}

fn length(body: Node, source: &str, parameters: &[ArrayParameter]) -> Result<ArrayBody, Error> {
    let bad = |n| {
        Error::unsupported(
            n,
            format!(
                "expected a direct array parameter Length return at {}",
                location(n)
            ),
        )
    };
    let only = |n| match significant_children(n).as_slice() {
        [child] => Ok(*child),
        _ => Err(bad(n)),
    };
    let inner = only(body)?;
    let expr = if body.kind() == "block" {
        if inner.kind() != "return_statement" {
            return Err(bad(inner));
        }
        only(inner)?
    } else {
        inner
    };
    let mut cursor = expr.walk();
    if expr.kind() != "member_access_expression"
        || !expr.children(&mut cursor).any(|n| n.kind() == ".")
    {
        return Err(bad(expr));
    }
    let children = significant_children(expr);
    let [receiver, member] = children.as_slice() else {
        return Err(bad(expr));
    };
    if receiver.kind() != "identifier"
        || member.kind() != "identifier"
        || node_text(*member, source) != "Length"
    {
        return Err(bad(expr));
    }
    let parameter = parameters
        .iter()
        .position(|p| {
            p.csharp_name == node_text(*receiver, source)
                && matches!(p.kind, ParameterKind::ReadOnlyArray(_))
        })
        .ok_or_else(|| bad(*receiver))?;
    Ok(ArrayBody::Length { parameter })
}

pub(crate) fn check(source: &str) -> Result<ArrayMethod, Error> {
    let tree = crate::check::parse(source)?;
    let class = single_class(tree.root_node())?;
    let method = single_method(class)?;
    reject_duplicate_modifiers(method, source)?;
    require_public_static(method, source)?;
    reject_method_extras(method)?;
    let attributes = method_attributes(method, source)?;
    let returns = method
        .child_by_field_name("returns")
        .ok_or_else(|| "missing result".to_string())?;
    expect_type(map_type(returns, source)?, PrimitiveType::I32, returns)?;
    let name = method
        .child_by_field_name("name")
        .ok_or_else(|| "missing name".to_string())?;
    let csharp_name = node_text(name, source);
    if class
        .child_by_field_name("name")
        .is_some_and(|n| node_text(n, source).trim_start_matches('@') == csharp_name)
    {
        return Err(Error::unsupported(
            name,
            format!("method cannot have its class name at {}", location(name)),
        ));
    }
    let method_name = rust_name(csharp_name, "method")?;
    let mut parameters = Vec::<ArrayParameter>::new();
    for node in parameter_nodes(method)? {
        let (name, ty) = parameter_parts(node, source)?;
        let mut cursor = node.walk();
        if node.children(&mut cursor).any(|n| n.kind() == "=") {
            return Err(Error::unsupported(
                node,
                format!("default parameters are not supported at {}", location(node)),
            ));
        }
        let original = node_text(name, source);
        if parameters.iter().any(|p| p.csharp_name == original) {
            return Err(Error::unsupported(
                name,
                format!("duplicate parameter at {}", location(name)),
            ));
        }
        let resolved = unique_name(rust_name(original, "parameter")?, |candidate| {
            parameters.iter().any(|p| p.rust_name == candidate)
        });
        parameters.push(ArrayParameter {
            csharp_name: original.to_owned(),
            rust_name: resolved,
            kind: kind(ty, source)?,
        });
    }
    let body = length(method_body(method)?, source, &parameters)?;
    Ok(ArrayMethod {
        csharp_name: csharp_name.to_owned(),
        rust_name: method_name,
        attributes,
        parameters,
        body,
    })
}

pub(crate) fn emit(method: &ArrayMethod) -> String {
    let mut out = format!("pub fn {}(", method.rust_name);
    for (i, p) in method.parameters.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        write!(out, "{}: ", p.rust_name).unwrap();
        match p.kind {
            ParameterKind::Scalar(ty) => out.push_str(ty.rust()),
            ParameterKind::ReadOnlyArray(ty) => write!(out, "&[{}]", ty.rust()).unwrap(),
        }
    }
    out.push_str(") -> i32 {\n");
    let ArrayBody::Length { parameter } = method.body;
    for (i, p) in method.parameters.iter().enumerate() {
        let name = &p.rust_name;
        match p.kind {
            ParameterKind::Scalar(_) => writeln!(out, "    let _ = {name};").unwrap(),
            ParameterKind::ReadOnlyArray(_) => {
                // Shadow the selected receiver with its checked length. No temporary can collide.
                let binding = if i == parameter { name.as_str() } else { "_" };
                writeln!(out,r#"    let {binding} = i32::try_from({name}.len()).expect("array length exceeds Int32");"#).unwrap();
            }
        }
    }
    writeln!(out, "    {}\n}}", method.parameters[parameter].rust_name).unwrap();
    out
}
