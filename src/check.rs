use crate::Error;
use crate::ir::{Access, Accessor};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};

use super::PrimitiveType;
use super::ir::{ArrayParameter, Expr, ExprKind, Method, ParameterKind, Statement};
use tree_sitter::{Node, Parser};

use crate::features::calls::{Calls, check_call};
use crate::features::control_flow::{check_conditional, check_for, check_if, check_loop};
use crate::features::literals::{check_integer, check_real};
use crate::features::method::{check_method, check_methods, single_class, single_method};
use crate::features::names::rust_name;
use crate::features::operators::{check_binary, check_postfix, check_prefix};
use crate::features::types::{coerce, map_type, numeric_cast};
use crate::features::variables::{check_assignment, check_local, is_side_effect, require_assigned};

impl PrimitiveType {
    pub(crate) fn csharp(self) -> &'static str {
        match self {
            Self::I32 => "int",
            Self::F32 => "float",
            Self::F64 => "double",
            Self::Bool => "bool",
            Self::Unit => "void",
        }
    }

    pub(crate) fn is_numeric(self) -> bool {
        matches!(self, Self::I32 | Self::F32 | Self::F64)
    }
}

pub(super) fn check(source: &str) -> Result<Method, Error> {
    let tree = parse(source)?;
    let class = single_class(tree.root_node())?;
    let method = single_method(class)?;
    check_method(method, source)
}

pub(super) fn check_program(source: &str) -> Result<crate::ir::Program, Error> {
    let tree = parse(source)?;
    check_methods(single_class(tree.root_node())?, source)
}

pub(crate) fn parse(source: &str) -> Result<tree_sitter::Tree, Error> {
    let mut parser = Parser::new();
    parser
        .set_language(&tree_sitter_c_sharp::LANGUAGE.into())
        .map_err(|error| format!("failed to load the C# grammar: {error}"))?;

    let tree = parser
        .parse(source, None)
        .ok_or_else(|| "failed to parse C# source".to_string())?;
    let root = tree.root_node();
    if root.has_error() {
        return Err(syntax_error(root, source));
    }

    Ok(tree)
}

pub(crate) struct Binding<'src> {
    pub(crate) csharp_name: &'src str,
    pub(crate) rust_name: String,
    pub(crate) ty: PrimitiveType,
}

#[derive(Default)]
struct Frame<'src> {
    scratch: HashMap<&'src str, crate::features::scratch::Binding>,
    bindings: Vec<Binding<'src>>,
    called: std::cell::RefCell<HashSet<&'src str>>,
    nested_declarations: HashSet<&'src str>,
}

#[derive(Default)]
pub(crate) struct LoopJumps<'src> {
    pub(crate) breaks: Option<Flow<'src>>,
    pub(crate) continues: Option<Flow<'src>>,
}

/// Read-only receivers are method parameters, never writable scalar bindings.
pub(crate) struct ArrayBinding {
    pub(crate) ordinal: usize,
    pub(crate) element: PrimitiveType,
    pub(crate) rust_name: String,
}

pub(crate) struct Scope<'src> {
    pub(crate) cell_arrays: bool,
    pub(crate) scratch_count: Option<usize>,
    pub(crate) composition: Cell<bool>,
    pub(crate) accessors: RefCell<Vec<Accessor>>,
    arrays: HashMap<&'src str, ArrayBinding>,
    pub(crate) calls: Calls,
    pub(crate) loops: Vec<LoopJumps<'src>>,
    frames: Vec<Frame<'src>>,
}

impl<'src> Scope<'src> {
    pub(crate) fn new() -> Self {
        Self {
            cell_arrays: false,
            scratch_count: None,
            composition: Cell::new(false),
            accessors: RefCell::default(),
            arrays: HashMap::new(),
            frames: vec![Frame::default()],
            loops: Vec::new(),
            calls: Calls::default(),
        }
    }

    pub(crate) fn array(&self, name: &str) -> Option<&ArrayBinding> {
        self.arrays.get(name)
    }

    pub(crate) fn receiver(&self, name: &str) -> Option<(crate::ir::Origin, PrimitiveType, &str)> {
        use crate::ir::Origin;
        if let Some(a) = self.array(name) {
            return Some((Origin::Parameter(a.ordinal), a.element, &a.rust_name));
        }
        let a = self.frames.iter().rev().find_map(|f| f.scratch.get(name))?;
        Some((Origin::Local(a.id), a.element, &a.rust_name))
    }

    fn unique_name(&self, base: String) -> String {
        crate::features::names::unique_name(base, |candidate| {
            self.accessors.borrow().iter().any(|a| a.name == candidate)
                || self
                    .frames
                    .iter()
                    .any(|f| f.scratch.values().any(|b| b.rust_name == candidate))
                || self.arrays.values().any(|a| a.rust_name == candidate)
                || self
                    .frames
                    .iter()
                    .flat_map(|f| &f.bindings)
                    .any(|b| b.rust_name == candidate)
        })
    }

    // Each operation on a given receiver shares a single method-level binding.
    pub(crate) fn accessor_name(&self, access: Access, result: PrimitiveType) -> String {
        if let Some(existing) = self.accessors.borrow().iter().find(|a| a.access == access) {
            debug_assert_eq!(existing.result, result);
            return existing.name.clone();
        }
        let base = match access {
            Access::Length(_) => "length",
            Access::Index(_) => "read",
        };
        let name = self.unique_name(base.to_owned());
        self.accessors.borrow_mut().push(Accessor {
            access,
            result,
            name: name.clone(),
        });
        name
    }

    /// Preserve parameter diagnostic order: duplicate name, Rust spelling, then type.
    pub(crate) fn register_parameter(
        &mut self,
        name: &'src str,
        node: Node,
        ordinal: usize,
        check_kind: impl FnOnce() -> Result<ParameterKind, Error>,
    ) -> Result<ArrayParameter, Error> {
        if self.lookup(name).is_some() || self.array(name).is_some() {
            return Err(Error::unsupported(
                node,
                format!("duplicate parameter at {}", location(node)),
            ));
        }
        let resolved = self.unique_name(rust_name(name, "parameter")?);
        let kind = check_kind()?;
        match kind {
            ParameterKind::Scalar(ty) => self.frames[0].bindings.push(Binding {
                csharp_name: name,
                rust_name: resolved.clone(),
                ty,
            }),
            ParameterKind::ReadOnlyArray(element) => {
                self.arrays.insert(
                    name,
                    ArrayBinding {
                        ordinal,
                        element,
                        rust_name: resolved.clone(),
                    },
                );
            }
        }
        Ok(ArrayParameter {
            csharp_name: name.to_owned(),
            rust_name: resolved,
            kind,
            mutable: false,
        })
    }

    // A later local in an enclosing scope would hide an earlier bare call.
    pub(crate) fn record_call(&self, name: &'src str) {
        for frame in &self.frames {
            frame.called.borrow_mut().insert(name);
        }
    }

    pub(crate) fn lookup(&self, name: &str) -> Option<&Binding<'src>> {
        self.frames
            .iter()
            .rev()
            .flat_map(|frame| &frame.bindings)
            .find(|binding| binding.csharp_name == name)
    }

    pub(crate) fn has_scratch(&self, name: &str) -> bool {
        self.frames.iter().any(|f| f.scratch.contains_key(name))
    }
    pub(crate) fn local_name(
        &self,
        csharp_name: &str,
        role: &str,
        node: Node,
    ) -> Result<String, Error> {
        let frame = self.frames.last().expect("scope has a frame");
        if frame.called.borrow().contains(csharp_name)
            || self.lookup(csharp_name).is_some()
            || self.array(csharp_name).is_some()
            || self.has_scratch(csharp_name)
            || frame.nested_declarations.contains(csharp_name)
        {
            return Err(format!(
                "name '{csharp_name}' is already declared at {}",
                location(node)
            )
            .into());
        }

        Ok(self.unique_name(rust_name(csharp_name, role)?))
    }
    pub(crate) fn bind_scratch(
        &mut self,
        name: &'src str,
        binding: crate::features::scratch::Binding,
    ) {
        self.frames
            .last_mut()
            .unwrap()
            .scratch
            .insert(name, binding);
        *self
            .scratch_count
            .as_mut()
            .expect("scoped allocation enabled") += 1;
    }

    pub(crate) fn declare(
        &mut self,
        csharp_name: &'src str,
        ty: PrimitiveType,
        role: &str,
        node: Node,
    ) -> Result<String, Error> {
        let rust_name = self.local_name(csharp_name, role, node)?;
        self.frames
            .last_mut()
            .expect("scope has a frame")
            .bindings
            .push(Binding {
                csharp_name,
                rust_name: rust_name.clone(),
                ty,
            });
        Ok(rust_name)
    }

    pub(crate) fn in_block<T>(
        &mut self,
        flow: &mut Flow<'src>,
        check: impl FnOnce(&mut Self, &mut Flow<'src>) -> T,
    ) -> T {
        self.frames.push(Frame::default());
        let result = check(self, flow);
        let block = self.frames.pop().expect("scope has a block");
        for binding in &block.bindings {
            flow.assigned.remove(binding.csharp_name);
            flow.maybe.remove(binding.csharp_name);
            // Jump paths leave the same lexical scope as normal fallthrough.
            if let Some(target) = self.loops.last_mut() {
                for path in target.breaks.iter_mut().chain(&mut target.continues) {
                    path.assigned.remove(binding.csharp_name);
                    path.maybe.remove(binding.csharp_name);
                }
            }
        }
        let enclosing = self
            .frames
            .last_mut()
            .expect("scope has an enclosing frame");
        // Later declarations in the enclosing block still conflict with nested names.
        enclosing
            .nested_declarations
            .extend(block.nested_declarations);
        enclosing
            .nested_declarations
            .extend(block.scratch.into_keys());
        enclosing.nested_declarations.extend(
            block
                .bindings
                .into_iter()
                .map(|binding| binding.csharp_name),
        );
        result
    }
}

/// Definite assignment at one point in the method.
///
/// `reachable` is false after a return or loop jump. A constant such as `true` does not make
/// the other branch unreachable: generated Rust checks initialization without
/// folding those conditions. `maybe` holds locals assigned on some paths only.
#[derive(Clone)]
pub(crate) struct Flow<'src> {
    pub(crate) reachable: bool,
    pub(crate) assigned: HashSet<&'src str>,
    pub(crate) maybe: HashSet<&'src str>,
}

impl<'src> Flow<'src> {
    pub(crate) fn with_parameters(scope: &Scope<'src>) -> Self {
        Self {
            reachable: true,
            assigned: scope
                .frames
                .iter()
                .flat_map(|frame| &frame.bindings)
                .map(|binding| binding.csharp_name)
                .collect(),
            maybe: HashSet::new(),
        }
    }
}

pub(crate) struct Checked<'src> {
    pub(crate) expr: Expr,
    pub(crate) when_true: Flow<'src>,
    pub(crate) when_false: Flow<'src>,
}

impl<'src> Checked<'src> {
    pub(crate) fn value(expr: Expr, flow: Flow<'src>) -> Self {
        Self {
            when_true: flow.clone(),
            when_false: flow,
            expr,
        }
    }

    pub(crate) fn after(&self) -> Flow<'src> {
        join(&self.when_true, &self.when_false)
    }
}

pub(crate) fn join<'src>(left: &Flow<'src>, right: &Flow<'src>) -> Flow<'src> {
    if left.reachable && !right.reachable {
        return left.clone();
    }
    if right.reachable && !left.reachable {
        return right.clone();
    }

    let mut names = HashSet::new();
    names.extend(left.assigned.iter().copied());
    names.extend(left.maybe.iter().copied());
    names.extend(right.assigned.iter().copied());
    names.extend(right.maybe.iter().copied());

    let mut assigned = HashSet::new();
    let mut maybe = HashSet::new();
    for name in names {
        let left_assigned = left.assigned.contains(name);
        let right_assigned = right.assigned.contains(name);
        if left_assigned && right_assigned {
            assigned.insert(name);
        } else if left_assigned
            || right_assigned
            || left.maybe.contains(name)
            || right.maybe.contains(name)
        {
            maybe.insert(name);
        }
    }
    Flow {
        reachable: left.reachable,
        assigned,
        maybe,
    }
}

pub(crate) fn check_statements<'src>(
    block: Node,
    source: &'src str,
    scope: &mut Scope<'src>,
    return_type: PrimitiveType,
    flow: &mut Flow<'src>,
    needs_mut: &mut HashSet<String>,
) -> Result<Vec<Statement>, Error> {
    let mut statements = Vec::new();
    for node in significant_children(block) {
        statements.push(check_statement(
            node,
            source,
            scope,
            return_type,
            flow,
            needs_mut,
        )?);
    }
    // Consume only this block's declarations. Outer writes belong to the enclosing scope.
    for statement in &mut statements {
        if let Statement::Let(locals) = statement {
            for local in locals {
                local.mutable = needs_mut.remove(&local.name);
            }
        }
    }
    Ok(statements)
}

pub(crate) fn check_statement<'src>(
    node: Node,
    source: &'src str,
    scope: &mut Scope<'src>,
    return_type: PrimitiveType,
    flow: &mut Flow<'src>,
    needs_mut: &mut HashSet<String>,
) -> Result<Statement, Error> {
    let node = concrete(node);
    match node.kind() {
        "return_statement" => {
            let value = significant_children(node).into_iter().next();
            if return_type == PrimitiveType::Unit {
                if value.is_some() {
                    return Err(Error::type_error(
                        node,
                        format!("void method cannot return a value at {}", location(node)),
                    ));
                }
                flow.reachable = false;
                return Ok(Statement::ReturnVoid);
            }
            let value = value.ok_or_else(|| {
                Error::type_error(
                    node,
                    format!(
                        "return statement must include an expression at {}",
                        location(node)
                    ),
                )
            })?;
            let checked = check_expression(value, source, scope, flow.clone(), needs_mut)?;
            *flow = checked.after();
            flow.reachable = false;
            Ok(Statement::Return(coerce(checked.expr, return_type, value)?))
        }
        "local_declaration_statement" => check_local(node, source, scope, flow, needs_mut),
        "break_statement" | "continue_statement" => {
            let target = scope
                .loops
                .last_mut()
                .ok_or_else(|| format!("{} outside a loop at {}", node.kind(), location(node)))?;
            let (paths, statement) = if node.kind() == "break_statement" {
                (&mut target.breaks, Statement::Break)
            } else {
                (&mut target.continues, Statement::Continue)
            };
            if flow.reachable {
                *paths = Some(match paths.take() {
                    Some(previous) => join(&previous, flow),
                    None => flow.clone(),
                });
                flow.reachable = false;
            }
            Ok(statement)
        }
        "while_statement" => check_loop(node, None, source, scope, return_type, flow, needs_mut),
        "for_statement" => check_for(node, source, scope, return_type, flow, needs_mut),
        "if_statement" => check_if(node, source, scope, return_type, flow, needs_mut),
        "block" => {
            let statements = scope.in_block(flow, |scope, flow| {
                check_statements(node, source, scope, return_type, flow, needs_mut)
            })?;
            Ok(Statement::Block(statements))
        }
        "expression_statement" => check_effect(
            only_significant_child(node)?,
            source,
            scope,
            flow,
            needs_mut,
        ),
        other => Err(unsupported_statement(other, node)),
    }
}

pub(crate) fn check_expression<'src>(
    node: Node,
    source: &'src str,
    scope: &Scope<'src>,
    flow: Flow<'src>,
    needs_mut: &mut HashSet<String>,
) -> Result<Checked<'src>, Error> {
    let node = concrete(node);
    match node.kind() {
        "identifier" => {
            let written = node_text(node, source);
            let binding = scope
                .lookup(written)
                .ok_or_else(|| unknown_name(written, node))?;
            require_assigned(&flow, binding.csharp_name, node)?;
            let expr = Expr::new(binding.ty, ExprKind::Name(binding.rust_name.clone()));
            Ok(Checked::value(expr, flow))
        }
        "parenthesized_expression" => {
            let inner = check_expression(
                only_significant_child(node)?,
                source,
                scope,
                flow,
                needs_mut,
            )?;
            Ok(Checked {
                expr: Expr::new(inner.expr.ty, ExprKind::Group(Box::new(inner.expr))),
                when_true: inner.when_true,
                when_false: inner.when_false,
            })
        }
        "cast_expression" => {
            let target = node
                .child_by_field_name("type")
                .ok_or_else(|| format!("cast is missing its type at {}", location(node)))?;
            let value = node
                .child_by_field_name("value")
                .ok_or_else(|| format!("cast is missing its operand at {}", location(node)))?;
            let ty = map_type(target, source)?;
            let operand = check_expression(value, source, scope, flow, needs_mut)?;
            let after = operand.after();
            Ok(Checked::value(numeric_cast(operand.expr, ty, node)?, after))
        }
        "invocation_expression" => check_call(node, source, scope, flow, needs_mut, false),
        "member_access_expression" | "element_access_expression" if scope.composition.get() => {
            crate::features::arrays::check_operand(node, source, scope, flow, needs_mut)
        }
        "conditional_expression" => check_conditional(node, source, scope, flow, needs_mut),
        "binary_expression" => check_binary(node, source, scope, flow, needs_mut),
        "prefix_unary_expression" => check_prefix(node, source, scope, flow, needs_mut),
        "postfix_unary_expression" => check_postfix(node, source, scope, flow, needs_mut),
        "assignment_expression" => check_assignment(node, source, scope, flow, needs_mut),
        "integer_literal" => Ok(Checked::value(check_integer(node, source, false)?, flow)),
        "real_literal" => Ok(Checked::value(check_real(node, source)?, flow)),
        "boolean_literal" => Ok(Checked::value(
            Expr::new(
                PrimitiveType::Bool,
                ExprKind::Bool(node_text(node, source) == "true"),
            ),
            flow,
        )),
        other => Err(unsupported_expression(other, node)),
    }
}

pub(crate) fn check_effect<'src>(
    inner: Node,
    source: &'src str,
    scope: &Scope<'src>,
    flow: &mut Flow<'src>,
    needs_mut: &mut HashSet<String>,
) -> Result<Statement, Error> {
    let inner = concrete(inner);
    if inner.kind() == "invocation_expression" {
        let checked = check_call(inner, source, scope, flow.clone(), needs_mut, true)?;
        *flow = checked.after();
        return Ok(Statement::Expression(checked.expr));
    }
    let checked = check_expression(inner, source, scope, flow.clone(), needs_mut)?;
    if !is_side_effect(&checked.expr) {
        return Err(Error::unsupported(
            inner,
            format!(
                "only assignment, increment, and decrement can be used as a statement at {}",
                location(inner)
            ),
        ));
    }
    *flow = checked.after();
    Ok(Statement::Expression(checked.expr))
}

pub(crate) fn unknown_name(name: &str, node: Node) -> String {
    format!(
        "unknown name '{name}' at {}; only parameters and locals are supported",
        location(node)
    )
}

fn unsupported_statement(kind: &str, node: Node) -> Error {
    unsupported(kind, node, "statement")
}

pub(crate) fn unsupported_expression(kind: &str, node: Node) -> Error {
    if kind == "invocation_expression" {
        return Error::unsupported(
            node,
            format!("method calls are not supported at {}", location(node)),
        );
    }
    unsupported(kind, node, "expression")
}

fn unsupported(kind: &str, node: Node, role: &str) -> Error {
    let message = match crate::features::refusal(kind) {
        Some(name) => format!("{name} are not supported at {}", location(node)),
        None => format!("unsupported {role} '{kind}' at {}", location(node)),
    };
    Error::unsupported(node, message)
}

fn syntax_error(root: Node, source: &str) -> Error {
    let problem = first_problem(root);
    // A missing internal token may have no visible tree-sitter node.
    // Keep the legacy message and locate its smallest visible parent.
    let mut span_node = problem.unwrap_or(root);
    if problem.is_none() {
        loop {
            let mut cursor = span_node.walk();
            let Some(child) = span_node.children(&mut cursor).find(Node::has_error) else {
                break;
            };
            span_node = child;
        }
    }
    Error::at(
        span_node,
        crate::ErrorCategory::Syntax,
        syntax_message(problem.unwrap_or(root), source),
    )
}

fn syntax_message(problem: Node, source: &str) -> String {
    if !problem.is_error() && !problem.is_missing() {
        return "syntax error in C# source".to_string();
    }
    let line = problem.start_position().row + 1;
    let column = problem.start_position().column + 1;
    if problem.is_missing() {
        return format!(
            "syntax error at line {line}, column {column}: missing {}",
            problem.kind()
        );
    }
    let snippet: String = node_text(problem, source)
        .split_whitespace()
        .next()
        .unwrap_or("")
        .chars()
        .take(40)
        .collect();
    if snippet.is_empty() {
        format!("syntax error at line {line}, column {column}")
    } else {
        format!("syntax error at line {line}, column {column} near '{snippet}'")
    }
}

fn first_problem(node: Node) -> Option<Node> {
    if node.is_error() || node.is_missing() {
        return Some(node);
    }
    let mut cursor = node.walk();
    if cursor.goto_first_child() {
        loop {
            if let Some(found) = first_problem(cursor.node()) {
                return Some(found);
            }
            if !cursor.goto_next_sibling() {
                break;
            }
        }
    }
    None
}

pub(crate) fn significant_children(node: Node) -> Vec<Node> {
    raw_children(node).into_iter().map(concrete).collect()
}

pub(crate) fn raw_children(node: Node) -> Vec<Node> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor)
        .filter(|child| !child.is_extra())
        .collect()
}

pub(crate) fn only_significant_child(node: Node) -> Result<Node, Error> {
    let children = significant_children(node);
    match children.as_slice() {
        [child] => Ok(*child),
        _ => Err(format!(
            "expected one expression at {}, found {}",
            location(node),
            children.len()
        )
        .into()),
    }
}

/// Skip tree-sitter supertype wrappers such as `expression` and `type`.
pub(crate) fn concrete(node: Node) -> Node {
    let mut current = node;
    loop {
        if !is_supertype(current.kind()) {
            return current;
        }
        let mut children = raw_children(current).into_iter();
        let Some(child) = children.next() else {
            return current;
        };
        if children.next().is_some() {
            return current;
        }
        current = child;
    }
}

fn is_supertype(kind: &str) -> bool {
    matches!(
        kind,
        "declaration"
            | "expression"
            | "non_lvalue_expression"
            | "lvalue_expression"
            | "literal"
            | "statement"
            | "type"
            | "type_declaration"
            | "pattern"
    )
}

pub(crate) fn location(node: Node) -> String {
    let start = node.start_position();
    format!("line {}, column {}", start.row + 1, start.column + 1)
}

pub(crate) fn node_text<'a>(node: Node, source: &'a str) -> &'a str {
    source.get(node.start_byte()..node.end_byte()).unwrap_or("")
}
