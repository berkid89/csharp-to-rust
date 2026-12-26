use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use tree_sitter::Node;

use crate::check::{
    Checked, Flow, Scope, check_expression, concrete, location, node_text, raw_children,
    unsupported_expression,
};
use crate::features::types::coerce;
use crate::ir::{Expr, ExprKind};
use crate::{Error, PrimitiveType};

pub(crate) struct Target {
    pub index: usize,
    pub rust_name: String,
    pub parameters: Vec<PrimitiveType>,
    pub result: PrimitiveType,
}

pub(crate) type Table = HashMap<String, Target>;

#[derive(Default)]
pub(crate) struct Calls {
    pub table: Rc<Table>,
    pub targets: RefCell<HashSet<usize>>,
}

pub(crate) fn check_call<'src>(
    node: Node,
    source: &'src str,
    scope: &Scope<'src>,
    mut flow: Flow<'src>,
    needs_mut: &mut HashSet<String>,
    statement: bool,
) -> Result<Checked<'src>, Error> {
    let unsupported = || {
        if scope.calls.table.is_empty() {
            unsupported_expression(node.kind(), node)
        } else {
            Error::unsupported(
                node,
                format!(
                    "expected an unqualified same-class method call with positional arguments at {}",
                    location(node)
                ),
            )
        }
    };
    let function = concrete(
        node.child_by_field_name("function")
            .ok_or_else(unsupported)?,
    );
    let name = node_text(function, source);
    if function.kind() != "identifier" || scope.lookup(name).is_some() {
        return Err(unsupported());
    }
    let target = scope.calls.table.get(name).ok_or_else(unsupported)?;
    if !statement && target.result == PrimitiveType::Unit {
        return Err(Error::type_error(
            node,
            format!("void call cannot supply a value at {}", location(node)),
        ));
    }
    let list = node
        .child_by_field_name("arguments")
        .ok_or_else(unsupported)?;
    let args = raw_children(list);
    if args.len() != target.parameters.len() {
        return Err(Error::type_error(
            list,
            format!(
                "method '{name}' expects {} arguments, got {} at {}",
                target.parameters.len(),
                args.len(),
                location(list)
            ),
        ));
    }
    let mut arguments = Vec::with_capacity(args.len());
    for (arg, &ty) in args.into_iter().zip(&target.parameters) {
        // Ref, out, in and named arguments also have non-expression tokens.
        let mut cursor = arg.walk();
        let mut parts = arg.children(&mut cursor).filter(|n| !n.is_extra());
        let (Some(value), None) = (parts.next(), parts.next()) else {
            return Err(unsupported());
        };
        if arg.kind() != "argument" || !value.is_named() {
            return Err(unsupported());
        }
        let checked = check_expression(value, source, scope, flow, needs_mut)?;
        flow = checked.after();
        arguments.push(coerce(checked.expr, ty, value)?);
    }
    scope.record_call(name);
    scope.calls.targets.borrow_mut().insert(target.index);
    Ok(Checked::value(
        Expr {
            ty: target.result,
            kind: ExprKind::Call {
                function: target.rust_name.clone(),
                arguments,
            },
        },
        flow,
    ))
}

// Remove callers with no incoming edges. A remaining cycle is direct or mutual recursion.
pub(crate) fn reject_cycles(edges: &[HashSet<usize>], class: Node) -> Result<(), Error> {
    let mut incoming = vec![0usize; edges.len()];
    for &target in edges.iter().flatten() {
        incoming[target] += 1;
    }
    let mut ready: Vec<_> = (0..edges.len()).filter(|&i| incoming[i] == 0).collect();
    while let Some(i) = ready.pop() {
        for &target in &edges[i] {
            incoming[target] -= 1;
            if incoming[target] == 0 {
                ready.push(target);
            }
        }
    }
    if incoming.iter().any(|&count| count != 0) {
        return Err(Error::unsupported(
            class,
            format!(
                "recursive method calls are not supported at {}",
                location(class)
            ),
        ));
    }
    Ok(())
}
