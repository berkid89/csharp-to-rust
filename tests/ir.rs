use csharp_to_rust::ir::{BinaryOp, ExprKind, Statement, UnaryOp, UpdateOp};
use csharp_to_rust::{PrimitiveType, analyze_method, emit_rust, transpile, transpile_method};

#[test]
fn analyzes_attributed_addition() {
    let method = analyze_method(
        r#"
        public static class Calculator {
            [GpuKernel]
            public static float Add(float a, float b) {
                return a + b;
            }
        }
        "#,
    )
    .unwrap();

    assert_eq!(method.csharp_name(), "Add");
    assert_eq!(method.rust_name(), "add");
    assert_eq!(method.attributes(), &["GpuKernel".to_string()]);
    assert_eq!(method.return_type(), PrimitiveType::F32);
    assert_eq!(method.parameters().len(), 2);
    assert_eq!(method.parameters()[0].csharp_name(), "a");
    assert_eq!(method.parameters()[0].rust_name(), "a");
    assert_eq!(method.parameters()[0].primitive_type(), PrimitiveType::F32);
    assert_eq!(method.parameters()[1].csharp_name(), "b");
    assert_eq!(method.parameters()[1].rust_name(), "b");
    assert_eq!(method.parameters()[1].primitive_type(), PrimitiveType::F32);

    let Statement::Return(expr) = &method.body()[0] else {
        panic!("expected a return, got {:?}", method.body());
    };
    assert_eq!(expr.ty(), PrimitiveType::F32);
    let ExprKind::Binary(BinaryOp::Add, left, right) = expr.kind() else {
        panic!("expected addition, got {:?}", expr.kind());
    };
    assert_eq!(left.ty(), PrimitiveType::F32);
    assert_eq!(right.ty(), PrimitiveType::F32);
    assert!(matches!(left.kind(), ExprKind::Name(name) if name == "a"));
    assert!(matches!(right.kind(), ExprKind::Name(name) if name == "b"));
}

#[test]
fn analyzes_expression_bodied_method() {
    let method = analyze_method(
        r#"
        public static class Calculator {
            [GpuKernel]
            public static float Add(float a, float b) => a + b;
        }
        "#,
    )
    .unwrap();

    assert_eq!(method.csharp_name(), "Add");
    assert_eq!(method.attributes(), &["GpuKernel".to_string()]);
    assert_eq!(method.body().len(), 1);
    let Statement::Return(expr) = &method.body()[0] else {
        panic!("expected a return, got {:?}", method.body());
    };
    assert_eq!(expr.ty(), PrimitiveType::F32);
    assert!(matches!(expr.kind(), ExprKind::Binary(BinaryOp::Add, ..)));
    assert_eq!(
        emit_rust(&method),
        "pub fn add(a: f32, b: f32) -> f32 {\n    a + b\n}\n"
    );
}

#[test]
fn analyzes_relu_if() {
    let method = analyze_method(include_str!("../examples/relu.cs")).unwrap();
    assert_eq!(method.csharp_name(), "Relu");
    assert_eq!(method.body().len(), 2);

    let Statement::If {
        condition,
        consequence,
        alternative,
    } = &method.body()[0]
    else {
        panic!("expected an if, got {:?}", method.body()[0]);
    };
    assert!(alternative.is_none());
    assert_eq!(condition.ty(), PrimitiveType::Bool);
    let ExprKind::Binary(BinaryOp::Less, left, right) = condition.kind() else {
        panic!("expected a comparison, got {:?}", condition.kind());
    };
    assert!(matches!(left.kind(), ExprKind::Name(name) if name == "value"));
    assert_eq!(left.ty(), PrimitiveType::F32);
    assert!(matches!(right.kind(), ExprKind::Real(number) if number == "0.0"));
    assert_eq!(right.ty(), PrimitiveType::F32);

    let Statement::Block(statements) = consequence.as_ref() else {
        panic!("expected a braced branch, got {consequence:?}");
    };
    let Statement::Return(returned) = &statements[0] else {
        panic!("expected a return from the branch, got {statements:?}");
    };
    assert_eq!(returned.ty(), PrimitiveType::F32);
    assert!(matches!(returned.kind(), ExprKind::Real(number) if number == "0.0"));

    let Statement::Return(returned) = &method.body()[1] else {
        panic!("expected a final return, got {:?}", method.body()[1]);
    };
    assert_eq!(returned.ty(), PrimitiveType::F32);
    assert!(matches!(returned.kind(), ExprKind::Name(name) if name == "value"));
}

#[test]
fn analyzes_initialized_local() {
    let method = analyze_method(include_str!("../examples/weighted_sum.cs")).unwrap();
    assert_eq!(method.body().len(), 2);

    let Statement::Let(locals) = &method.body()[0] else {
        panic!("expected a local, got {:?}", method.body()[0]);
    };
    assert_eq!(locals.len(), 1);
    assert_eq!(locals[0].name(), "weighted");
    assert!(!locals[0].is_mutable());
    assert_eq!(locals[0].primitive_type(), PrimitiveType::F32);
    let initializer = locals[0].initializer().expect("initialized local");
    assert_eq!(initializer.ty(), PrimitiveType::F32);
    let ExprKind::Binary(BinaryOp::Multiply, left, right) = initializer.kind() else {
        panic!("expected a product, got {:?}", initializer.kind());
    };
    assert!(matches!(left.kind(), ExprKind::Name(name) if name == "a"));
    assert_eq!(left.ty(), PrimitiveType::F32);
    assert!(matches!(right.kind(), ExprKind::Name(name) if name == "weight"));
    assert_eq!(right.ty(), PrimitiveType::F32);

    let Statement::Return(expr) = &method.body()[1] else {
        panic!("expected a return, got {:?}", method.body()[1]);
    };
    assert_eq!(expr.ty(), PrimitiveType::F32);
    assert!(matches!(
        expr.kind(),
        ExprKind::Binary(BinaryOp::Add, left, right)
            if matches!(left.kind(), ExprKind::Name(name) if name == "weighted")
            && matches!(right.kind(), ExprKind::Name(name) if name == "b")
    ));
}

#[test]
fn keeps_csharp_parameter_names_and_rust_names() {
    let method = analyze_method(
        r#"
        public class Box {
            public static float Scale(float InputScale) { return InputScale; }
        }
        "#,
    )
    .unwrap();

    assert_eq!(method.parameters()[0].csharp_name(), "InputScale");
    assert_eq!(method.parameters()[0].rust_name(), "input_scale");
    let Statement::Return(expr) = &method.body()[0] else {
        panic!("expected a return, got {:?}", method.body());
    };
    assert!(matches!(expr.kind(), ExprKind::Name(name) if name == "input_scale"));
}

#[test]
fn analyzes_assignment_and_increment() {
    let source = r#"
        public class Box {
            public static int Adjust(int value, bool up) {
                int count;
                if (up) {
                    count = value;
                    count++;
                } else {
                    (count) = value;
                    --count;
                }
                return ++count;
            }
        }
    "#;
    let method = analyze_method(source).unwrap();
    assert!(!method.parameters()[0].is_mutable());
    assert!(!method.parameters()[1].is_mutable());

    let Statement::Let(locals) = &method.body()[0] else {
        panic!("expected a local, got {:?}", method.body()[0]);
    };
    assert_eq!(locals[0].name(), "count");
    assert!(locals[0].is_mutable());
    assert!(locals[0].initializer().is_none());

    let Statement::If {
        consequence,
        alternative,
        ..
    } = &method.body()[1]
    else {
        panic!("expected an if, got {:?}", method.body()[1]);
    };
    let Statement::Block(statements) = consequence.as_ref() else {
        panic!("expected a block, got {consequence:?}");
    };
    assert!(matches!(
        &statements[0],
        Statement::Expression(expr)
            if matches!(expr.kind(), ExprKind::Assign(name, _) if name == "count")
    ));
    assert!(matches!(
        &statements[1],
        Statement::Expression(expr)
            if matches!(expr.kind(), ExprKind::Update(UpdateOp::PostIncrement, name) if name == "count")
    ));
    let Some(alternative) = alternative else {
        panic!("expected an else");
    };
    let Statement::Block(statements) = alternative.as_ref() else {
        panic!("expected an else block, got {alternative:?}");
    };
    assert!(matches!(
        &statements[1],
        Statement::Expression(expr)
            if matches!(expr.kind(), ExprKind::Update(UpdateOp::PreDecrement, name) if name == "count")
    ));

    let Statement::Return(expr) = &method.body()[2] else {
        panic!("expected a return, got {:?}", method.body()[2]);
    };
    assert!(matches!(
        expr.kind(),
        ExprKind::Update(UpdateOp::PreIncrement, name) if name == "count"
    ));
    assert_eq!(emit_rust(&method), transpile(source).unwrap());
}

#[test]
fn emit_rust_matches_transpile() {
    let sources = [
        include_str!("../examples/add.cs"),
        include_str!("../examples/relu.cs"),
        include_str!("../examples/weighted_sum.cs"),
        r#"
        public class MathOperations {
            public static int Sign(int value) {
                if (value < 0) {
                    return -1;
                } else if (value > 0) {
                    return 1;
                } else {
                    return 0;
                }
            }
        }
        "#,
    ];
    for source in sources {
        let method = analyze_method(source).unwrap();
        assert_eq!(emit_rust(&method), transpile(source).unwrap());
    }
}

#[test]
fn transpile_method_metadata_matches_the_analyzed_method() {
    let source = include_str!("../examples/relu.cs");
    let method = analyze_method(source).unwrap();
    let transpiled = transpile_method(source).unwrap();

    assert_eq!(transpiled.csharp_name, "Relu");
    assert_eq!(transpiled.rust_name, "relu");
    assert_eq!(transpiled.return_type, PrimitiveType::F32);
    assert_eq!(transpiled.attributes, ["GpuKernel".to_string()]);
    assert_eq!(
        transpiled.parameters,
        vec![csharp_to_rust::Parameter {
            name: "value".to_string(),
            primitive_type: PrimitiveType::F32,
        }]
    );
    assert_eq!(
        transpiled.rust_source,
        "\
pub fn relu(value: f32) -> f32 {
    if value < 0.0f32 {
        return 0.0f32;
    }
    return value;
}
"
    );

    assert_eq!(transpiled.csharp_name, method.csharp_name());
    assert_eq!(transpiled.rust_name, method.rust_name());
    assert_eq!(transpiled.return_type, method.return_type());
    assert_eq!(transpiled.attributes, method.attributes());
    assert_eq!(transpiled.rust_source, emit_rust(&method));
    assert_eq!(transpiled.parameters.len(), method.parameters().len());
    for (transpiled_parameter, parameter) in transpiled.parameters.iter().zip(method.parameters()) {
        assert_eq!(transpiled_parameter.name, parameter.rust_name());
        assert_eq!(
            transpiled_parameter.primitive_type,
            parameter.primitive_type()
        );
    }
}

#[test]
fn invalid_source_returns_an_error() {
    let syntax = analyze_method(
        "public class Box { public static int Broken(int value) { return value + ; } }",
    )
    .unwrap_err();
    assert!(
        syntax.message().contains("syntax error"),
        "expected a syntax error, got {syntax}"
    );

    let unsupported = analyze_method(
        r#"
        public class Box {
            public static int Sum(int value) {
                foreach (int i in new int[] { value }) { return i; }
            }
        }
        "#,
    )
    .unwrap_err();
    assert!(
        unsupported.message().contains("loops"),
        "expected a loop error, got {unsupported}"
    );
}

#[test]
fn remainder_preserves_operand_type() {
    let method = analyze_method(
        "public class C { public static double Rem(double x, double y) { return x % y; } }",
    )
    .unwrap();
    let Statement::Return(expr) = &method.body()[0] else {
        panic!("expected return")
    };
    assert_eq!(expr.ty(), PrimitiveType::F64);
    assert!(matches!(
        expr.kind(),
        ExprKind::Binary(BinaryOp::Remainder, ..)
    ));
}

#[test]
fn integer_bitwise_ir_distinguishes_boolean_and_integer_operators() {
    for (token, op) in [
        ("&", BinaryOp::BitAnd),
        ("|", BinaryOp::BitOr),
        ("^", BinaryOp::BitXor),
        ("<<", BinaryOp::ShiftLeft),
        (">>", BinaryOp::ShiftRight),
    ] {
        let source = format!(
            "public class C {{ public static int F(int x, int n) {{ return ~x {token} n; }} }}"
        );
        let method = analyze_method(&source).unwrap();
        let Statement::Return(expr) = &method.body()[0] else {
            panic!("expected return")
        };
        let ExprKind::Binary(actual, left, _) = expr.kind() else {
            panic!("expected binary operator")
        };
        assert_eq!(*actual, op);
        assert_eq!(expr.ty(), PrimitiveType::I32);
        assert!(matches!(left.kind(), ExprKind::Unary(UnaryOp::BitNot, _)));
    }
}

#[test]
fn folds_masked_shifts_and_bitwise_constants() {
    let method = analyze_method(
        "public class C { public static int F() { return ~((1 << -1) >> 33) & 255; } }",
    )
    .unwrap();
    let Statement::Return(expr) = &method.body()[0] else {
        panic!("expected return")
    };
    assert!(matches!(expr.kind(), ExprKind::Integer(255)));
}

#[test]
fn compound_assignment_stores_a_typed_read_before_the_rhs() {
    for (token, expected) in [
        ("+=", BinaryOp::Add),
        ("-=", BinaryOp::Subtract),
        ("*=", BinaryOp::Multiply),
        ("/=", BinaryOp::Divide),
        ("%=", BinaryOp::Remainder),
    ] {
        let source = format!(
            "public class C {{ public static int F(int x) {{ return x {token} (x = 5); }} }}"
        );
        let method = analyze_method(&source).unwrap();
        assert!(method.parameters()[0].is_mutable());
        let Statement::Return(expr) = &method.body()[0] else {
            panic!("expected return")
        };
        let ExprKind::Assign(target, stored) = expr.kind() else {
            panic!("expected store")
        };
        let ExprKind::Binary(op, left, rhs) = stored.kind() else {
            panic!("expected binary computation")
        };
        assert_eq!(expr.ty(), PrimitiveType::I32);
        assert_eq!(stored.ty(), expr.ty());
        assert_eq!(*op, expected);
        assert!(matches!(left.kind(), ExprKind::Name(name) if name == target));
        assert!(
            matches!(rhs.kind(), ExprKind::Group(inner) if matches!(inner.kind(), ExprKind::Assign(name, _) if name == target))
        );
    }
}

#[test]
fn conditional_ir_keeps_the_selector_and_both_typed_arms() {
    let method = analyze_method(
        "public class C { public static int F(bool flag, int x) => flag ? x++ : 0; }",
    )
    .unwrap();
    let Statement::Return(expr) = &method.body()[0] else {
        panic!("expected return")
    };
    let ExprKind::Conditional {
        condition,
        consequence,
        alternative,
    } = expr.kind()
    else {
        panic!("expected conditional")
    };
    assert_eq!(condition.ty(), PrimitiveType::Bool);
    assert_eq!(expr.ty(), PrimitiveType::I32);
    assert_eq!(consequence.ty(), expr.ty());
    assert_eq!(alternative.ty(), expr.ty());
    assert!(matches!(
        consequence.kind(),
        ExprKind::Update(UpdateOp::PostIncrement, _)
    ));
    assert!(matches!(alternative.kind(), ExprKind::Integer(0)));
}

#[test]
fn inferred_local_ir_records_checked_types_and_mutability() {
    let method = analyze_method(
        "public class C { public static int F(int x) {
        var n = x++; var a = 1f; var b = 2.0; var ok = n > 0;
        if (ok) { n++; } return n;
    } }",
    )
    .unwrap();
    for (index, ty) in [
        PrimitiveType::I32,
        PrimitiveType::F32,
        PrimitiveType::F64,
        PrimitiveType::Bool,
    ]
    .into_iter()
    .enumerate()
    {
        let Statement::Let(locals) = &method.body()[index] else {
            panic!("expected local")
        };
        assert_eq!(locals.len(), 1);
        assert_eq!(locals[0].primitive_type(), ty);
        assert_eq!(locals[0].initializer().unwrap().ty(), ty);
        assert_eq!(locals[0].is_mutable(), index == 0);
    }
    assert!(method.parameters()[0].is_mutable());
}

#[test]
fn widening_ir_preserves_intermediate_types() {
    let method = analyze_method(
        "public class C { public static double F(int x) {
        float a = x; double b; b = a; return x + 1f;
    } }",
    )
    .unwrap();
    let Statement::Let(locals) = &method.body()[0] else {
        panic!("expected local")
    };
    let init = locals[0].initializer().unwrap();
    assert_eq!(init.ty(), PrimitiveType::F32);
    assert!(matches!(init.kind(), ExprKind::Widen(x) if x.ty() == PrimitiveType::I32));
    let Statement::Expression(assign) = &method.body()[2] else {
        panic!("expected assignment")
    };
    let ExprKind::Assign(_, value) = assign.kind() else {
        panic!("expected store")
    };
    assert_eq!(value.ty(), PrimitiveType::F64);
    assert!(matches!(value.kind(), ExprKind::Widen(a) if a.ty() == PrimitiveType::F32));
    let Statement::Return(result) = &method.body()[3] else {
        panic!("expected return")
    };
    assert_eq!(result.ty(), PrimitiveType::F64);
    let ExprKind::Widen(sum) = result.kind() else {
        panic!("expected widened sum")
    };
    assert_eq!(sum.ty(), PrimitiveType::F32);
    let ExprKind::Binary(BinaryOp::Add, left, right) = sum.kind() else {
        panic!("expected sum")
    };
    assert_eq!(left.ty(), PrimitiveType::F32);
    assert!(matches!(left.kind(), ExprKind::Widen(x) if x.ty() == PrimitiveType::I32));
    assert!(matches!(right.kind(), ExprKind::Real(_)));
}

#[test]
fn explicit_cast_ir_distinguishes_identity_and_widening_from_coercion() {
    let method =
        analyze_method("public class C { public static double F(int x) => (float)(int)x; }")
            .unwrap();
    let Statement::Return(result) = &method.body()[0] else {
        panic!("expected return")
    };
    let ExprKind::Widen(single) = result.kind() else {
        panic!("expected implicit widening")
    };
    let ExprKind::Cast(identity) = single.kind() else {
        panic!("expected explicit widening")
    };
    let ExprKind::Cast(input) = identity.kind() else {
        panic!("expected identity cast")
    };
    assert_eq!(result.ty(), PrimitiveType::F64);
    assert_eq!(single.ty(), PrimitiveType::F32);
    assert_eq!(identity.ty(), PrimitiveType::I32);
    assert_eq!(input.ty(), PrimitiveType::I32);
    assert!(matches!(input.kind(), ExprKind::Name(name) if name == "x"));
}

#[test]
fn while_ir_marks_repeated_outer_writes_but_not_fresh_body_locals() {
    let method = analyze_method(
        "public class C { public static int F(int n) {
        int x; while (n > 0) { int y; y = n--; x = y; } x = 2; return x;
    } }",
    )
    .unwrap();
    let Statement::Let(outer) = &method.body()[0] else {
        panic!("expected outer declaration")
    };
    assert!(outer[0].is_mutable());
    assert!(method.parameters()[0].is_mutable());
    let Statement::While { condition, body } = &method.body()[1] else {
        panic!("expected while")
    };
    assert_eq!(condition.ty(), PrimitiveType::Bool);
    let Statement::Block(statements) = body.as_ref() else {
        panic!("expected block")
    };
    let Statement::Let(inner) = &statements[0] else {
        panic!("expected inner declaration")
    };
    assert!(!inner[0].is_mutable());
}

#[test]
fn classic_for_lowers_to_scoped_initializer_and_while() {
    let method = analyze_method(
        "public class C { public static int F(int n) {
        for (int i = 0; i < n; i++) { n--; } return n;
    } }",
    )
    .unwrap();
    let Statement::Block(scope) = &method.body()[0] else {
        panic!("expected loop scope")
    };
    let [Statement::Let(locals), Statement::While { condition, body }] = scope.as_slice() else {
        panic!("expected initializer and loop")
    };
    assert!(locals[0].is_mutable());
    assert_eq!(condition.ty(), PrimitiveType::Bool);
    let Statement::Block(steps) = body.as_ref() else {
        panic!("expected loop steps")
    };
    assert!(
        matches!(steps.as_slice(), [Statement::Block(_), Statement::Expression(update)] if
        matches!(update.kind(), ExprKind::Update(UpdateOp::PostIncrement, name) if name == "i"))
    );
}

#[test]
fn loop_jumps_lower_update_only_before_continue() {
    let method = analyze_method(
        "public class C { public static int F(int n) {
        for(int i=0;i<n;i++) if(i==1) break; else continue;
        return n;
    } }",
    )
    .unwrap();
    let Statement::Block(scope) = &method.body()[0] else {
        panic!()
    };
    let Statement::While { body, .. } = &scope[1] else {
        panic!()
    };
    let Statement::If {
        consequence,
        alternative: Some(other),
        ..
    } = body.as_ref()
    else {
        panic!()
    };
    assert!(matches!(consequence.as_ref(), Statement::Break));
    let Statement::Block(items) = other.as_ref() else {
        panic!()
    };
    assert!(matches!(
        items.as_slice(),
        [Statement::Expression(_), Statement::Continue]
    ));
}

#[test]
fn void_preserves_method_api_and_distinguishes_bare_returns() {
    let source =
        "public class C { [Kernel] public static void Run(int n) { if(n==0) return; n++; } }";
    let method = analyze_method(source).unwrap();
    let ty: PrimitiveType = method.return_type();
    assert_eq!(ty, PrimitiveType::Unit);
    let meta = transpile_method(source).unwrap();
    assert_eq!(meta.return_type, ty);
    assert_eq!(meta.attributes, ["Kernel"]);
    assert_eq!(meta.parameters[0].primitive_type, PrimitiveType::I32);
    let [
        Statement::If { consequence, .. },
        Statement::Expression(expr),
    ] = method.body()
    else {
        panic!()
    };
    assert!(matches!(consequence.as_ref(), Statement::ReturnVoid));
    assert_eq!(expr.ty(), PrimitiveType::I32);
    assert_eq!(emit_rust(&method), transpile(source).unwrap());
}
