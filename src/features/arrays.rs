use crate::check::{Binding, Flow, Scope, check_expression};
use std::collections::HashSet;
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

fn check_return<'src>(
    body: Node,
    source: &'src str,
    parameters: &mut [ArrayParameter],
    scope: &Scope<'src>,
    result: PrimitiveType,
) -> Result<ArrayBody, Error> {
    let bad = |n| {
        Error::unsupported(
            n,
            format!(
                "expected a direct array parameter Length or index return at {}",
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
    let children = significant_children(expr);
    let [receiver, member] = children.as_slice() else {
        return Err(bad(expr));
    };
    if receiver.kind() != "identifier" {
        return Err(bad(*receiver));
    }
    let parameter = parameters
        .iter()
        .position(|p| {
            p.csharp_name == node_text(*receiver, source)
                && matches!(p.kind, ParameterKind::ReadOnlyArray(_))
        })
        .ok_or_else(|| bad(*receiver))?;
    let mut cursor = expr.walk();
    if expr.kind() == "member_access_expression"
        && member.kind() == "identifier"
        && node_text(*member, source) == "Length"
        && expr.children(&mut cursor).any(|n| n.kind() == ".")
    {
        expect_type(PrimitiveType::I32, result, expr)?;
        return Ok(ArrayBody::Length { parameter });
    }
    if expr.kind() != "element_access_expression" || member.kind() != "bracketed_argument_list" {
        return Err(bad(expr));
    }
    let arg = only(*member)?;
    let mut cursor = arg.walk();
    if arg.kind() != "argument" || arg.children(&mut cursor).filter(|n| !n.is_extra()).count() != 1
    {
        return Err(bad(arg));
    }
    let value = only(arg)?;
    let ParameterKind::ReadOnlyArray(element) = parameters[parameter].kind else {
        unreachable!()
    };
    expect_type(element, result, expr)?;
    let mut writes = HashSet::new();
    let index = check_expression(
        value,
        source,
        scope,
        Flow::with_parameters(scope),
        &mut writes,
    )?
    .expr;
    expect_type(index.ty, PrimitiveType::I32, value)?;
    for p in parameters {
        p.mutable = writes.contains(&p.rust_name);
    }
    Ok(ArrayBody::Index { parameter, index })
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
    let result = map_type(returns, source)?;
    let mut bindings = Vec::new();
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
        let kind = kind(ty, source)?;
        if let ParameterKind::Scalar(ty) = kind {
            bindings.push(Binding {
                csharp_name: original,
                rust_name: resolved.clone(),
                ty,
            });
        }
        parameters.push(ArrayParameter {
            mutable: false,
            csharp_name: original.to_owned(),
            rust_name: resolved,
            kind,
        });
    }
    let body = check_return(
        method_body(method)?,
        source,
        &mut parameters,
        &Scope::from_bindings(bindings),
        result,
    )?;
    Ok(ArrayMethod {
        result,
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
        if p.mutable {
            out.push_str("mut ");
        }
        write!(out, "{}: ", p.rust_name).unwrap();
        match p.kind {
            ParameterKind::Scalar(ty) => out.push_str(ty.rust()),
            ParameterKind::ReadOnlyArray(ty) => write!(out, "&[{}]", ty.rust()).unwrap(),
        }
    }
    writeln!(out, ") -> {} {{", method.result.rust()).unwrap();
    for (i, p) in method.parameters.iter().enumerate() {
        let name = &p.rust_name;
        match p.kind {
            ParameterKind::Scalar(_) => writeln!(out, "    let _ = {name};").unwrap(),
            ParameterKind::ReadOnlyArray(_) => {
                // Shadow the selected receiver with its checked length. No temporary can collide.
                let binding = if matches!(method.body,ArrayBody::Length{parameter} if i==parameter)
                {
                    name.as_str()
                } else {
                    "_"
                };
                writeln!(out,r#"    let {binding} = i32::try_from({name}.len()).expect("array length exceeds Int32");"#).unwrap();
            }
        }
    }
    match &method.body {
        ArrayBody::Length { parameter } => {
            writeln!(out, "    {}", method.parameters[*parameter].rust_name).unwrap()
        }
        ArrayBody::Index { parameter, index } => {
            let tmp = unique_name("index".to_owned(), |name| {
                method.parameters.iter().any(|p| p.rust_name == name)
            });
            write!(out, "    let {tmp}: i32 = ").unwrap();
            // The initializer already delimits the entire expression.
            let mut value = index;
            while let crate::ir::ExprKind::Group(inner) = value.kind() {
                value = inner;
            }
            crate::emit::emit_expr(value, &mut out);
            out.push_str(";\n");
            // Postfix updates can leave a final scalar value unused by the caller.
            for p in method.parameters.iter().filter(|p| p.mutable) {
                writeln!(out, "    let _ = &{};", p.rust_name).unwrap();
            }
            let array = &method.parameters[*parameter].rust_name;
            writeln!(out,r#"    {array}[usize::try_from({tmp}).expect("negative or unrepresentable array index")]"#).unwrap();
        }
    }
    out.push_str("}\n");
    out
}
