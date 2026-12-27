use crate::check::{Checked, Flow, Scope, check_expression};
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
use crate::ir::{
    Access, Accessor, ArrayBody, ArrayMethod, ArrayParameter, Expr, ExprKind, Origin, ParameterKind,
};
use crate::{Error, PrimitiveType};

pub(super) fn kind(node: Node, source: &str) -> Result<ParameterKind, Error> {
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

fn bad_read(n: Node) -> Error {
    Error::unsupported(
        n,
        format!(
            "expected a direct array parameter Length or index return at {}",
            location(n)
        ),
    )
}

fn only(n: Node) -> Result<Node, Error> {
    match significant_children(n).as_slice() {
        [child] => Ok(*child),
        _ => Err(bad_read(n)),
    }
}

enum Read<'tree> {
    Length(Origin),
    Index {
        parameter: Origin,
        element: PrimitiveType,
        value: Node<'tree>,
    },
}

fn read<'tree, 'a>(
    expr: Node<'tree>,
    source: &str,
    scope: &'a Scope,
) -> Result<(Read<'tree>, &'a str), Error> {
    let children = significant_children(expr);
    let [receiver, member] = children.as_slice() else {
        return Err(bad_read(expr));
    };
    if receiver.kind() != "identifier" {
        return Err(bad_read(*receiver));
    }
    let (parameter, element, name) = scope
        .receiver(node_text(*receiver, source))
        .ok_or_else(|| bad_read(*receiver))?;

    let mut cursor = expr.walk();
    if expr.kind() == "member_access_expression"
        && member.kind() == "identifier"
        && node_text(*member, source) == "Length"
        && expr.children(&mut cursor).any(|n| n.kind() == ".")
    {
        return Ok((Read::Length(parameter), name));
    }
    if expr.kind() != "element_access_expression" || member.kind() != "bracketed_argument_list" {
        return Err(bad_read(expr));
    }
    let arg = only(*member)?;
    let mut cursor = arg.walk();
    if arg.kind() != "argument" || arg.children(&mut cursor).filter(|n| !n.is_extra()).count() != 1
    {
        return Err(bad_read(arg));
    }
    let value = only(arg)?;
    Ok((
        Read::Index {
            parameter,
            element,
            value,
        },
        name,
    ))
}

pub(crate) fn check_store<'src>(
    (left, operator, op, right): (Node, Node, crate::ir::StoreOp, Option<Node>),
    source: &'src str,
    scope: &Scope<'src>,
    flow: Flow<'src>,
    writes: &mut HashSet<String>,
) -> Result<Checked<'src>, Error> {
    use crate::ir::StoreOp;
    let receiver = significant_children(left)
        .first()
        .copied()
        .ok_or_else(|| bad_read(left))?;
    scope
        .receiver(node_text(receiver, source))
        .filter(|_| receiver.kind() == "identifier")
        .ok_or_else(|| {
            Error::unsupported(
                receiver,
                format!(
                    "expected an array parameter as store receiver at {}",
                    location(receiver)
                ),
            )
        })?;
    let (
        Read::Index {
            parameter,
            element,
            value,
        },
        rust_name,
    ) = read(left, source, scope).map_err(|_| {
        Error::unsupported(
            left,
            format!(
                "expected a single element store target at {}",
                location(left)
            ),
        )
    })?
    else {
        return Err(bad_read(left));
    };
    if !matches!(op, StoreOp::Assign) && !element.is_numeric() {
        return Err(Error::type_error(
            operator,
            format!("numeric array element required at {}", location(operator)),
        ));
    }
    let index = check_index(value, source, scope, flow, writes)?;
    let mut after = index.after();
    let mut arguments = vec![index.expr];
    if let Some(right) = right {
        let rhs = check_expression(right, source, scope, after, writes)?;
        after = rhs.after();
        arguments.push(if matches!(op, StoreOp::Assign) {
            crate::features::types::coerce(rhs.expr, element, right)?
        } else {
            expect_type(rhs.expr.ty, element, right)?;
            rhs.expr
        });
    }
    let mut expr = Expr::new(
        element,
        ExprKind::Call {
            function: rust_name.into(),
            arguments,
        },
    );
    expr.store = Some(crate::ir::ElementPlace {
        origin: parameter,
        element,
        op,
    });
    Ok(Checked::value(expr, after))
}

fn check_index<'src>(
    value: Node,
    source: &'src str,
    scope: &Scope<'src>,
    flow: Flow<'src>,
    writes: &mut HashSet<String>,
) -> Result<Checked<'src>, Error> {
    // The index sees scalar bindings only. Restore the context even on a diagnostic.
    let enabled = scope.composition.replace(false);
    let checked = check_expression(value, source, scope, flow, writes);
    scope.composition.set(enabled);
    let checked = checked?;
    expect_type(checked.expr.ty, PrimitiveType::I32, value)?;
    Ok(checked)
}

pub(crate) fn check_operand<'src>(
    node: Node,
    source: &'src str,
    scope: &Scope<'src>,
    flow: Flow<'src>,
    writes: &mut HashSet<String>,
) -> Result<Checked<'src>, Error> {
    let (operand, name) = read(node, source, scope)?;
    let (origin, ty, index, after) = match operand {
        Read::Length(origin) => (origin, PrimitiveType::I32, None, flow),
        Read::Index {
            parameter,
            element,
            value,
        } => {
            let index = check_index(value, source, scope, flow, writes)?;
            let after = index.after();
            (parameter, element, Some(index.expr), after)
        }
    };
    // Parameter readers live in the prelude. Locals exist only after their declaration.
    let (binding, access, local_read) = match origin {
        Origin::Parameter(i) => {
            let access = if index.is_some() {
                Access::Index(i)
            } else {
                Access::Length(i)
            };
            (scope.accessor_name(access, ty), Some(access), None)
        }
        Origin::Local(id) => (name.to_owned(), None, Some(id)),
    };
    let kind = match index {
        Some(index) => ExprKind::Call {
            function: binding,
            arguments: vec![index],
        },
        None => ExprKind::Name(binding),
    };
    let mut expr = Expr::new(ty, kind);
    expr.access = access;
    expr.local_read = local_read;
    Ok(Checked::value(expr, after))
}

fn check_return<'src>(
    body: Node,
    source: &'src str,
    parameters: &mut [ArrayParameter],
    scope: &Scope<'src>,
    result: PrimitiveType,
) -> Result<ArrayBody, Error> {
    let inner = only(body)?;
    let expr = if body.kind() == "block" {
        if inner.kind() != "return_statement" {
            return Err(bad_read(inner));
        }
        only(inner)?
    } else {
        inner
    };
    let (parameter, element, value) = match read(expr, source, scope)?.0 {
        Read::Length(Origin::Parameter(parameter)) => {
            expect_type(PrimitiveType::I32, result, expr)?;
            return Ok(ArrayBody::Length { parameter });
        }
        Read::Index {
            parameter: Origin::Parameter(parameter),
            element,
            value,
        } => (parameter, element, value),
        _ => return Err(bad_read(expr)),
    };
    expect_type(element, result, expr)?;
    let mut writes = HashSet::new();
    let index = check_index(
        value,
        source,
        scope,
        Flow::with_parameters(scope),
        &mut writes,
    )?
    .expr;
    for p in parameters {
        p.mutable = writes.contains(&p.rust_name);
    }
    Ok(ArrayBody::Index { parameter, index })
}

pub(crate) struct Header<'tree, 'src> {
    pub(crate) csharp_name: &'src str,
    pub(crate) rust_name: String,
    pub(crate) attributes: Vec<String>,
    pub(crate) parameters: Vec<ArrayParameter>,
    pub(crate) result: PrimitiveType,
    pub(crate) scope: Scope<'src>,
    pub(crate) body: Node<'tree>,
}

pub(crate) fn header<'tree, 'src>(
    root: Node<'tree>,
    source: &'src str,
) -> Result<Header<'tree, 'src>, Error> {
    let class = single_class(root)?;
    let method = single_method(class)?;
    method_header(class, method, source)
}

pub(crate) fn program_headers<'tree, 'src>(
    class: Node<'tree>,
    source: &'src str,
) -> Result<Vec<Header<'tree, 'src>>, Error> {
    collect_headers(class, source, false)
}

pub(crate) fn collect_headers<'tree, 'src>(
    class: Node<'tree>,
    source: &'src str,
    scoped: bool,
) -> Result<Vec<Header<'tree, 'src>>, Error> {
    let mut targets = crate::features::calls::Targets::default();
    let mut headers = Vec::new();
    let mut has_array = false;
    for method in crate::features::method::declarations(class, false)? {
        let mut h = method_header(class, method, source)?;
        let kinds: Vec<_> = h.parameters.iter().map(ArrayParameter::kind).collect();
        has_array |= kinds
            .iter()
            .any(|k| matches!(k, ParameterKind::ReadOnlyArray(_)));
        targets.register(method, h.csharp_name, &mut h.rust_name, kinds, h.result)?;
        headers.push(h);
    }
    if !has_array && !scoped {
        return Err("expected a read-only array parameter".to_string().into());
    }
    let table = targets.finish();
    for h in &mut headers {
        h.scope.calls.table = table.clone();
        h.scope.calls.array_program = true;
    }
    Ok(headers)
}

fn method_header<'tree, 'src>(
    class: Node<'tree>,
    method: Node<'tree>,
    source: &'src str,
) -> Result<Header<'tree, 'src>, Error> {
    reject_duplicate_modifiers(method, source)?;
    require_public_static(method, source)?;
    reject_method_extras(method)?;
    let attributes = method_attributes(method, source)?;
    let returns = method
        .child_by_field_name("returns")
        .ok_or_else(|| "missing result".to_string())?;
    let result = map_type(returns, source)?;
    let mut scope = Scope::new();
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
        parameters
            .push(scope.register_parameter(original, name, parameters.len(), || kind(ty, source))?);
    }
    Ok(Header {
        csharp_name,
        rust_name: method_name,
        attributes,
        parameters,
        result,
        scope,
        body: method_body(method)?,
    })
}

pub(crate) fn check(source: &str) -> Result<ArrayMethod, Error> {
    let tree = crate::check::parse(source)?;
    let Header {
        csharp_name,
        rust_name: method_name,
        attributes,
        mut parameters,
        result,
        scope,
        body,
    } = header(tree.root_node(), source)?;
    let body = check_return(body, source, &mut parameters, &scope, result)?;
    Ok(ArrayMethod {
        result,
        csharp_name: csharp_name.to_owned(),
        rust_name: method_name,
        attributes,
        parameters,
        body,
    })
}

pub(crate) fn emit_header(
    name: &str,
    parameters: &[ArrayParameter],
    result: PrimitiveType,
    direct_length: Option<usize>,
    accessors: &[Accessor],
    cells: bool,
) -> String {
    let mut out = format!("pub fn {name}(");
    for (i, p) in parameters.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        if p.mutable {
            out.push_str("mut ");
        }
        write!(out, "{}: ", p.rust_name).unwrap();
        match p.kind {
            ParameterKind::Scalar(ty) => out.push_str(ty.rust()),
            ParameterKind::ReadOnlyArray(ty) if cells => {
                write!(out, "&[::core::cell::Cell<{}>]", ty.rust()).unwrap()
            }
            ParameterKind::ReadOnlyArray(ty) => write!(out, "&[{}]", ty.rust()).unwrap(),
        }
    }
    writeln!(out, ") -> {} {{", result.rust()).unwrap();
    for (i, p) in parameters.iter().enumerate() {
        let name = &p.rust_name;
        match p.kind {
            ParameterKind::Scalar(_) => writeln!(out, "    let _ = {name};").unwrap(),
            ParameterKind::ReadOnlyArray(_) => {
                let binding = if direct_length == Some(i) {
                    name.as_str()
                } else {
                    accessors
                        .iter()
                        .find(|a| a.access == Access::Length(i))
                        .map_or("_", |a| a.name.as_str())
                };
                writeln!(out,r#"    let {binding} = i32::try_from({name}.len()).expect("array length exceeds Int32");"#).unwrap();
            }
        }
    }
    for accessor in accessors {
        if let Access::Index(ordinal) = accessor.access {
            let array = &parameters[ordinal].rust_name;
            let reader = &accessor.name;
            let arg = unique_name("index".into(), |name| name == array);
            let ty = accessor.result.rust();
            let load = if cells { ".get()" } else { "" };
            writeln!(out,r#"    let {reader} = |{arg}: i32| -> {ty} {{ {array}[usize::try_from({arg}).expect("negative or unrepresentable array index")]{load} }};"#).unwrap();
        }
    }
    out
}

pub(crate) fn emit(method: &ArrayMethod) -> String {
    let direct_length = match method.body {
        ArrayBody::Length { parameter } => Some(parameter),
        ArrayBody::Index { .. } => None,
    };
    let mut out = emit_header(
        &method.rust_name,
        &method.parameters,
        method.result,
        direct_length,
        &[],
        false,
    );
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixed_targets_keep_source_order_and_reject_shadowing() {
        use crate::features::calls::resolve;
        use ParameterKind::{ReadOnlyArray, Scalar};
        use PrimitiveType::{Bool, F32, F64, I32};
        let source = "class C {
            public static int Run(int[] a) => Pick(a,1,a,true);
            public static int Pick(int[] x,int i,int[] y,bool ok)=>x[i];
            public static double pick(float[] Pick,double Run)=>Run;
            public static int Helper(int i)=>i;
        }";
        let tree = crate::check::parse(source).unwrap();
        let headers = program_headers(single_class(tree.root_node()).unwrap(), source).unwrap();
        let first = &headers[0].scope;
        let target = resolve(first, "Pick").unwrap();
        assert_eq!(target.index, 1);
        assert_eq!(
            target.parameters,
            [
                ReadOnlyArray(I32),
                Scalar(I32),
                ReadOnlyArray(I32),
                Scalar(Bool)
            ]
        );
        assert_eq!(target.rust_name, "pick");
        let other = resolve(first, "pick").unwrap();
        assert_eq!(other.rust_name, "pick_2");
        assert_eq!(other.rust_name, headers[2].rust_name);
        assert_eq!(other.parameters, [ReadOnlyArray(F32), Scalar(F64)]);
        assert_eq!(other.result, F64);
        assert_eq!(resolve(first, "Helper").unwrap().index, 3);
        assert!(resolve(&headers[2].scope, "Pick").is_none());
        assert!(resolve(&headers[2].scope, "Run").is_none());
        assert!(crate::analyze_program(source).is_err());
    }

    #[test]
    fn mixed_signatures_reject_unsupported_programs() {
        for members in [
            "public static int F(int[] a)=>1; public static int F(float[] a)=>2;",
            "public static int F(int i)=>i;",
            "public static void F(int[] a){}",
            "public static int F(int[][] a)=>1;",
            "public static int F(int[] a,int a)=>1;",
        ] {
            let source = format!("class C {{ {members} }}");
            let tree = crate::check::parse(&source).unwrap();
            assert!(
                program_headers(single_class(tree.root_node()).unwrap(), &source).is_err(),
                "{members}"
            );
        }
    }

    #[test]
    fn header_keeps_receivers_out_of_scalar_flow() {
        let source =
            "class C { public static int Size(bool[] Data, double[] data) => data.Length; }";
        let tree = crate::check::parse(source).unwrap();
        let h = header(tree.root_node(), source).unwrap();
        let flow = Flow::with_parameters(&h.scope);
        assert!(flow.assigned.is_empty() && flow.maybe.is_empty());
        assert!(h.scope.lookup("Data").is_none());
        assert!(h.scope.lookup("data").is_none());
        let receiver = h.scope.array("data").unwrap();
        assert_eq!(receiver.ordinal, 1);
        assert_eq!(receiver.element, PrimitiveType::F64);
        assert_eq!(h.parameters[receiver.ordinal].rust_name(), "data_2");
        assert_eq!(h.scope.array("Data").unwrap().element, PrimitiveType::Bool);
        assert!(h.scope.array("DATA").is_none());
    }

    #[test]
    fn nested_locals_respect_both_parameter_kinds() {
        let source =
            "class C { public static int At(int[] Data, int data, int[] data_2) => Data[data]; }";
        let tree = crate::check::parse(source).unwrap();
        let Header {
            mut scope,
            body,
            parameters,
            ..
        } = header(tree.root_node(), source).unwrap();
        let mut flow = Flow::with_parameters(&scope);
        assert_eq!(flow.assigned, HashSet::from(["data"]));
        assert_eq!(parameters[2].rust_name(), "data_2_2");
        let declare = |scope: &mut Scope<'_>, name: &'static str| {
            scope.declare(name, PrimitiveType::I32, "local", body)
        };
        for _ in 0..2 {
            scope.in_block(&mut flow, |scope, flow| {
                assert_eq!(declare(scope, "DATA").unwrap(), "data_3");
                scope.in_block(flow, |scope, _| {
                    for name in ["Data", "data", "data_2"] {
                        assert!(
                            declare(scope, name)
                                .unwrap_err()
                                .message()
                                .contains("already declared")
                        );
                    }
                    assert_eq!(scope.array("data_2").unwrap().ordinal, 2);
                    assert_eq!(scope.lookup("data").unwrap().rust_name, "data_2");
                    assert_eq!(declare(scope, "Data_2").unwrap(), "data_2_3");
                });
            });
            assert!(scope.lookup("DATA").is_none());
            assert_eq!(scope.array("Data").unwrap().ordinal, 0);
        }
    }
}

#[cfg(test)]
mod operands;
