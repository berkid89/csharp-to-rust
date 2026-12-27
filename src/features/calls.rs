use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use tree_sitter::Node;

use crate::check::{
    Checked, Flow, Scope, check_expression, concrete, location, node_text, raw_children,
    unsupported_expression,
};
use crate::features::types::coerce;
use crate::ir::{ArgumentSlot, Expr, ExprKind, ParameterKind, ProgramCall};
use crate::{Error, PrimitiveType};

pub(crate) struct Target {
    pub index: usize,
    pub rust_name: String,
    pub parameters: Vec<ParameterKind>,
    pub result: PrimitiveType,
}

pub(crate) type Table = HashMap<String, Target>;

#[derive(Default)]
pub(crate) struct Calls {
    pub(crate) array_program: bool,
    pub table: Rc<Table>,
    pub targets: RefCell<HashSet<usize>>,
}

#[derive(Default)]
pub(crate) struct Targets {
    table: Table,
    used: HashSet<String>,
}

impl Targets {
    pub(crate) fn register(
        &mut self,
        node: Node,
        name: &str,
        rust_name: &mut String,
        parameters: Vec<ParameterKind>,
        result: PrimitiveType,
    ) -> Result<(), Error> {
        if self.table.contains_key(name) {
            return Err(Error::unsupported(
                node,
                format!(
                    "duplicate or overloaded method '{name}' at {}",
                    location(node)
                ),
            ));
        }
        let base = rust_name.clone();
        let mut suffix = 2;
        while !self.used.insert(rust_name.clone()) {
            *rust_name = format!("{base}_{suffix}");
            suffix += 1;
        }
        let index = self.table.len();
        self.table.insert(
            name.to_owned(),
            Target {
                index,
                rust_name: rust_name.clone(),
                parameters,
                result,
            },
        );
        Ok(())
    }

    pub(crate) fn finish(self) -> Rc<Table> {
        Rc::new(self.table)
    }
}

pub(crate) fn resolve<'a>(scope: &'a Scope<'_>, name: &str) -> Option<&'a Target> {
    if scope.lookup(name).is_some() || scope.array(name).is_some() || scope.has_scratch(name) {
        return None;
    }
    scope.calls.table.get(name)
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
    if function.kind() != "identifier" {
        return Err(unsupported());
    }
    let target = resolve(scope, name).ok_or_else(unsupported)?;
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
    // Composition is temporarily disabled while checking a scalar-only index.
    if scope.calls.array_program && (statement || !scope.composition.get()) {
        return Err(unsupported());
    }
    let mut slots = scope
        .calls
        .array_program
        .then(|| Vec::with_capacity(args.len()));
    let mut arguments = Vec::with_capacity(args.len());
    for (arg, &formal) in args.into_iter().zip(&target.parameters) {
        // Ref, out, in and named arguments also have non-expression tokens.
        let mut cursor = arg.walk();
        let mut parts = arg.children(&mut cursor).filter(|n| !n.is_extra());
        let (Some(value), None) = (parts.next(), parts.next()) else {
            return Err(unsupported());
        };
        if arg.kind() != "argument" || !value.is_named() {
            return Err(unsupported());
        }
        match formal {
            ParameterKind::Scalar(ty) => {
                let checked = check_expression(value, source, scope, flow, needs_mut)?;
                flow = checked.after();
                if let Some(slots) = &mut slots {
                    slots.push(ArgumentSlot::Scalar(arguments.len()));
                }
                arguments.push(coerce(checked.expr, ty, value)?);
            }
            ParameterKind::ReadOnlyArray(element) => {
                let slots = slots.as_mut().ok_or_else(unsupported)?;
                let binding = (value.kind() == "identifier")
                    .then(|| scope.array(node_text(value, source)))
                    .flatten()
                    .filter(|a| a.element == element)
                    .ok_or_else(|| {
                        Error::type_error(
                            value,
                            format!("expected a matching array parameter at {}", location(value)),
                        )
                    })?;
                slots.push(ArgumentSlot::Slice {
                    rust_name: binding.rust_name.clone(),
                    caller_parameter: binding.ordinal,
                    element,
                });
            }
        }
    }
    scope.record_call(name);
    scope.calls.targets.borrow_mut().insert(target.index);
    let mut expr = Expr::new(
        target.result,
        ExprKind::Call {
            function: target.rust_name.clone(),
            arguments,
        },
    );
    expr.program_call = slots.map(|slots| {
        Box::new(ProgramCall {
            target: target.index,
            slots,
        })
    });
    Ok(Checked::value(expr, flow))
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
