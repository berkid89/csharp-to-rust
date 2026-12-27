//! Private allocation statements. Only the scoped checker enables this path.
use super::types::{expect_type, map_type};
use crate::{
    Error, PrimitiveType,
    check::{Flow, Scope, check_expression, location, node_text, significant_children},
    ir::{Expr, ParameterKind, Statement},
};
use std::{collections::HashSet, fmt::Write};
use tree_sitter::Node;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LocalId(usize);

#[derive(Clone, Debug)]
pub(crate) struct Binding {
    pub(crate) id: LocalId,
    pub(crate) rust_name: String,
    pub(crate) element: PrimitiveType,
}

fn unsupported(node: Node) -> Error {
    Error::unsupported(
        node,
        format!(
            "expected one explicit T[] name = new T[length] at {}",
            location(node)
        ),
    )
}

pub(crate) fn check<'src>(
    declaration: Node,
    source: &'src str,
    scope: &mut Scope<'src>,
    flow: &Flow<'src>,
    writes: &mut HashSet<String>,
    id: usize,
) -> Result<Statement, Error> {
    let [ty, decl] = significant_children(declaration)[..] else {
        return Err(unsupported(declaration));
    };
    let ParameterKind::ReadOnlyArray(element) = super::arrays::kind(ty, source)? else {
        return Err(unsupported(ty));
    };
    let [name, new] = significant_children(decl)[..] else {
        return Err(unsupported(decl));
    };
    if decl.kind() != "variable_declarator"
        || name.kind() != "identifier"
        || new.kind() != "array_creation_expression"
    {
        return Err(unsupported(decl));
    }
    let original = node_text(name, source);
    let rust_name = scope
        .local_name(original, "local", name)
        .map_err(|e| Error::unsupported(name, e.to_string()))?;
    let [array] = significant_children(new)[..] else {
        return Err(unsupported(new));
    };
    let [base, rank] = significant_children(array)[..] else {
        return Err(unsupported(array));
    };
    expect_type(map_type(base, source)?, element, base)?;
    let [size] = significant_children(rank)[..] else {
        return Err(unsupported(rank));
    };
    if array.kind() != "array_type"
        || rank.kind() != "array_rank_specifier"
        || !rank
            .children(&mut rank.walk())
            .filter(|n| !n.is_extra())
            .map(|n| n.kind())
            .eq(["[", size.kind(), "]"])
    {
        return Err(unsupported(rank));
    }
    let text = node_text(size, source);
    if text == original {
        return Err(Error::unsupported(
            size,
            format!("array cannot size itself at {}", location(size)),
        ));
    }
    let literal = |n: Node| {
        n.kind() == "integer_literal"
            && node_text(n, source)
                .bytes()
                .all(|c| c.is_ascii_digit() || c == b'_')
    };
    let mut length = match size.kind() {
        "identifier" => {
            check_expression(size, source, scope, flow.clone(), writes)
                .map_err(|e| Error::type_error(size, e.to_string()))?
                .expr
        }
        _ => {
            let (digits, negative) = match significant_children(size).as_slice() {
                _ if literal(size) => (size, false),
                [n] if size.kind() == "prefix_unary_expression"
                    && literal(*n)
                    && size
                        .child(0)
                        .is_some_and(|op| matches!(op.kind(), "+" | "-")) =>
                {
                    (*n, text.starts_with('-'))
                }
                _ => {
                    return Err(Error::unsupported(
                        size,
                        format!(
                            "expected decimal int literal or assigned int variable at {}",
                            location(size)
                        ),
                    ));
                }
            };
            super::literals::check_integer(digits, source, negative)
                .map_err(|msg| Error::type_error(size, msg))?
        }
    };
    expect_type(length.ty, PrimitiveType::I32, size)?;
    if length.constant_integer().is_some_and(|n| n < 0) {
        return Err(Error::type_error(
            size,
            format!("negative array length at {}", location(size)),
        ));
    }
    // Length is a scalar expression. The attached declaration is never a scalar binding.
    let binding = Binding {
        id: LocalId(id),
        rust_name,
        element,
    };
    scope.bind_scratch(original, binding.clone());
    length.allocation = Some(Box::new(binding));
    Ok(Statement::Expression(length))
}

pub(crate) fn emit(binding: &Binding, length: &Expr, out: &mut String) {
    let ty = binding.element.rust();
    let name = &binding.rust_name;
    let LocalId(id) = binding.id;
    write!(out, "let {name} = {{ let count_{id} = usize::try_from(").unwrap();
    crate::emit::emit_return_value(length, out);
    write!(out,r#").expect("negative or unrepresentable array length"); ::core::alloc::Layout::array::<::core::cell::Cell<{ty}>>(count_{id}).expect("array layout overflow"); let mut buffer = ::std::vec::Vec::<::core::cell::Cell<{ty}>>::new(); buffer.try_reserve_exact(count_{id}).expect("array reservation failed"); buffer.resize_with(count_{id}, ::core::cell::Cell::default); buffer }}; let {name} = {name}.as_slice(); let _ = {name};"#).unwrap();
}
