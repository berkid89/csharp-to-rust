#[test]
fn rejects_foreach_loops() {
    let for_error = super::transpile(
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
        for_error.contains("loops"),
        "expected a loop error, got {for_error}"
    );
}

#[test]
fn transpiles_if_else_and_boolean_operators() {
    let sign = super::transpile(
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
    )
    .unwrap();
    assert_eq!(
        sign,
        "\
pub fn sign(value: i32) -> i32 {
    if value < 0 {
        return -1;
    } else if value > 0 {
        return 1;
    } else {
        return 0;
    }
}
"
    );
    super::assert_compiles("sign", &sign);

    let check = super::transpile(
        r#"
        public class MathOperations {
            public static bool Check(int value, bool flag) {
                bool negative = value < 0 || value <= -1;
                bool positive = value > 0 && value >= 1;
                bool same = value == 0 || value != 1;
                return negative || positive || same && !flag;
            }
        }
        "#,
    )
    .unwrap();
    assert_eq!(
        check,
        "\
pub fn check(value: i32, flag: bool) -> bool {
    let negative: bool = value < 0 || value <= -1;
    let positive: bool = value > 0 && value >= 1;
    let same: bool = value == 0 || value != 1;
    return negative || positive || same && !flag;
}
"
    );
    super::assert_compiles("check", &check);
}

#[test]
fn checks_return_types_and_paths_before_emitting() {
    for (body, message) in [
        ("return false;", "cannot use bool where int is required"),
        (
            "if (flag) { return 1; } else { return false; }",
            "cannot use bool where int is required",
        ),
        (
            "if (flag) { return 1; }",
            "does not return a value on every path",
        ),
    ] {
        let source =
            format!("public class Example {{ public static int Check(bool flag) {{ {body} }} }}");
        let error = super::transpile(&source).unwrap_err();
        assert!(error.contains(message), "{body}: {error}");
    }
}

#[test]
fn conditional_evaluates_one_arm_and_joins_assignments() {
    let mut rust = String::new();
    for method in [
        "int Nested(int x) => x < 0 ? -1 : x == 0 ? 0 : 1;",
        "int Effects(bool b, int x) { int y = b ? x++ : --x; return y * 10 + x; }",
        "int Skip(int x) => x == 0 ? 0 : 12 / x;",
        "int Assign(bool b) { int x; int y = b ? (x = 1) : (x = 2); return x + y; }",
        "int Paths(bool b) { int x; return b && (x = 2) > 0 ? x : 0; }",
        "int Other(bool b) { int x; return b || (x = 0) > 0 ? 3 : x; }",
        "bool Test(bool b, int x) => b ? x > 0 : x < 0;",
        "float Single(bool b) => b ? -0f : .5f;",
        "double Wide(bool b) => 2.0 * (b ? 1.5 : 3.0);",
    ] {
        let source = format!("public class C {{ public static {method} }}");
        rust.push_str(&super::transpile(&source).unwrap_or_else(|e| panic!("{method}: {e}")));
    }
    super::assert_runs(
        "conditional",
        &rust,
        r#"
        assert_eq!([nested(-2), nested(0), nested(3)], [-1, 0, 1]);
        assert_eq!((effects(true, 3), effects(false, 3)), (34, 22));
        assert_eq!((skip(0), skip(3)), (0, 4));
        assert_eq!((assign(true), assign(false)), (2, 4));
        assert_eq!((paths(true), paths(false)), (2, 0));
        assert_eq!((other(true), other(false)), (3, 0));
        assert!(test(true, 1) && test(false, -1));
        assert_eq!(single(true).to_bits(), (-0f32).to_bits());
        assert_eq!(wide(false), 6.0);
    "#,
    );
}

#[test]
fn rejects_invalid_conditional_types_and_unproven_reads() {
    for (body, reason) in [
        ("return 1 ? 2 : 3;", "cannot use int where bool"),
        ("return b ? 1 : 2f;", "conditional arms"),
        ("return b ? true : 2;", "conditional arms"),
        (
            "int x; int y = b ? (x = 1) : 0; return x;",
            "not assigned on every path",
        ),
        (
            "int x; return b ? (x = 1) : x;",
            "read before it is assigned",
        ),
        (
            "int x; if (b ? a && (x=1)>0 : a && (x=2)>0) return x; return 0;",
            "not assigned on every path",
        ),
        ("return 1 / (true ? 0 : 1);", "division by zero"),
        ("return 1 / (1f < 2f ? 0 : 1);", "division by zero"),
        (
            "return 2147483647 + ((1.0 + 2.0 == 3.0) ? 1 : 0);",
            "overflow in constant expression",
        ),
        ("return 1 / (!(2 < 1) && true ? 0 : 1);", "division by zero"),
    ] {
        let source =
            format!("public class C {{ public static int F(bool a, bool b) {{ {body} }} }}");
        let err = super::transpile(&source).unwrap_err();
        assert!(err.contains(reason), "{body}: {err}");
    }
}

#[test]
fn while_checks_before_each_iteration_and_preserves_writes() {
    let mut rust = String::new();
    for method in [
        "int Sum(int n) { int sum = 0; while (n > 0) { sum += n; n--; } return sum; }",
        "int Counter(int n) { int i = 0; while (i < n) i++; return i; }",
        "int Test(int n) { int i = 0; while (i++ < n); return i; }",
        "int Last(int n) { int x; while ((x = n--) > 0) { } return x; }",
        "int Scoped(int n) { int x; int sum = 0; while (n > 0) { int y; y = n--; x = y; sum += x; } x = 2; return sum + x; }",
        "int Nested(int n) { int sum = 0; while (n > 0) { var k = n--; while (k > 0) { k--; sum++; } } return sum; }",
        "int Guard(int n) { int x; int s = 0; while (n > 0 && (x = n--) > 0) s += x; return s; }",
        "int Exit(int n) { int x; while (n-- > 0 || (x = n) > 0) { } return x; }",
        "int Early(int n) { while (n > 0) { if (n == 2) return n; n--; } return -1; }",
    ] {
        let source = format!("public class C {{ public static {method} }}");
        rust.push_str(&super::transpile(&source).unwrap_or_else(|e| panic!("{method}: {e}")));
    }
    super::assert_runs(
        "while_loops",
        &rust,
        r#"
        assert_eq!((sum(0), sum(5)), (0, 15));
        assert_eq!((counter(-3), counter(5)), (0, 5));
        assert_eq!((test(0), test(3)), (1, 4));
        assert_eq!((last(-2), last(3)), (-2, 0));
        assert_eq!((scoped(0), scoped(3)), (2, 8));
        assert_eq!(nested(4), 10);
        assert_eq!((guard(0), guard(3)), (0, 6));
        assert_eq!((exit(0), exit(3)), (-1, -1));
        assert_eq!((early(0), early(4)), (-1, 2));
    "#,
    );
}

#[test]
fn while_rejects_unproven_flow_and_unsupported_transfers() {
    for (body, reason) in [
        (
            "int x; while (n > 0) { x = n--; } return x;",
            "not assigned on every path",
        ),
        (
            "int x; while (n > 0 && (x = n--) > 0) { } return x;",
            "not assigned on every path",
        ),
        (
            "int x; while (x > 0) { x = 1; } return 0;",
            "read before it is assigned",
        ),
        ("while (n > 0) { int x = n--; } return x;", "unknown name"),
        ("while (n > 0) return n;", "does not return"),
        ("while (true) { return n; }", "does not return"),
        ("while (n) { n--; } return n;", "cannot use int where bool"),
        ("break; return n;", "break"),
        ("continue; return n;", "continue"),
        ("do { n--; } while (n > 0); return n;", "loops"),
    ] {
        let source = format!("public class C {{ public static int F(int n) {{ {body} }} }}");
        let error = super::transpile(&source).unwrap_err();
        assert!(error.contains(reason), "{body}: {error}");
    }
}

#[test]
fn classic_for_preserves_order_scope_and_dynamic_bounds() {
    let mut rust = String::new();
    for method in [
        "int Sum(int n) { int s = 0; for (int i = 0; i < n; i++) s += i; return s; }",
        "int Dynamic(int n) { int s = 0; for (var i = 0; i < n; ++i) { s += i; n--; } return s; }",
        "int Nested(int n) { int s = 0; for (int i=0; i<n; i++) for (int j=0; j<i; j++) s++; return s; }",
        "int Order(int n) { int i; int s = 0; for (i = n++; i < n++ + 2; i += 2) { s = s * 10 + i; } return s * 100 + i * 10 + n; }",
        "int Siblings(int n) { int s = 0; for (int i=0; i<n; i++) s++; for (int i=n; i>0; i--) s++; return s; }",
        "int Body(int n) { int x; for (int i=0; i<n; i += x) { x = 1; } x = 3; return x; }",
        "int Early(int n) { for (int i = 0; i < n; i++) { if (i == 2) return i; } return -1; }",
        "int First(int n) { for (int i=0; i<n; i++) return i; return -1; }",
        "int Empty(int n) { int i; for (i = 0; i < n; i = i + 1); return i; }",
    ] {
        let source = format!("public class C {{ public static {method} }}");
        rust.push_str(&super::transpile(&source).unwrap_or_else(|e| panic!("{method}: {e}")));
    }
    super::assert_runs(
        "classic_for",
        &rust,
        r#"
        assert_eq!((sum(0), sum(5)), (0, 10));
        assert_eq!(dynamic(5), 3);
        assert_eq!(nested(5), 10);
        assert_eq!(order(1), 13576);
        assert_eq!(siblings(4), 8);
        assert_eq!((body(0), body(4)), (3, 3));
        assert_eq!((early(1), early(4)), (-1, 2));
        assert_eq!((first(0), first(3)), (-1, 0));
        assert_eq!((empty(0), empty(4)), (0, 4));
    "#,
    );
}

#[test]
fn classic_for_rejects_invalid_flow_and_unsupported_headers() {
    for body in [
        "for (int i=0; i<n; i++) { } return i;",
        "int x; for (int i=0; i<n; i++) x=i; return x;",
        "int x; for (int i=0; i<n; i+=x) { } return 1;",
        "for (int i=0; i<n; i+=x) { int x = 1; } return 1;",
        "for (int i=0; i<n; i++) return i;",
        "for (int i=0; i<n; missing++) return i; return n;",
        "for (int i=0; i; i++) { } return n;",
        "for (int i=0; i<n; i++) { int i=2; } return n;",
        "for (int i=0,j=0; i<n; i++) { } return n;",
        "int i; for (i=0,n=1; i<n; i++) { } return n;",
        "for (int i=0; i<n; i++,n--) { } return n;",
        "for (int i; n>0; n--) { } return n;",
        "for (; n>0; n--) { } return n;",
        "for (int i=0; ; i++) { } return n;",
        "for (int i=0; i<n;) i++; return n;",
        "for (int i=0; i<n; i+1) { } return n;",
        "int x; for (int i=0; i<n; i+=x) { if(i==1) continue; x=1; } return n;",
        "int x; while(n>0) { x=1; break; } return x;",
        "int x; while(n>0) { x=1; continue; } return x;",
        "while(n>0) { break; }",
        "while(n>0) { goto stop; } stop: return n;",
    ] {
        let source = format!("public class C {{ public static int F(int n) {{ {body} }} }}");
        assert!(super::transpile(&source).is_err(), "{body}");
    }
}

#[test]
fn loop_jumps_preserve_update_order_and_assignment() {
    let mut rust = String::new();
    for method in [
        "int Jump0() { int guard=0; int sum=0; for(int i=0; i<5 && guard<8; i+=1){guard+=1; if(i==1)continue; sum+=i;} return sum*10+guard; }",
        "int Jump1() { int i=0; for(i=0;i<5;i+=1){if(i==2)break;} return i; }",
        "int Jump2() { int sum=0; for(int i=0;i<3;i+=1){int j=0; while(j<3){j+=1;if(j==1)continue;if(j==3)break;sum+=1;}sum+=10;}return sum; }",
        "int Early(int n) { for(int i=0;i<n;i+=1/i) { if(i==0) return i; break; } return -1; }",
        "int Steps(int n) { int x; int i; for(i=0;i<n;i+=x){ if(i==0){int y=1; x=y; continue;} x=2; } return i; }",
        "int Only(int n) { int i; for(i=0;i<n;i++) continue; return i; }",
        "int Outer(int n) { int s=0; for(int i=0;i<n;i++){ for(int j=0;j<3;j++){ if(j==0) continue; s++; } if(i==0) continue; s+=10; } return s; }",
    ] {
        let source = format!("public class C {{ public static {method} }}");
        rust.push_str(&super::transpile(&source).unwrap_or_else(|e| panic!("{method}: {e}")));
    }
    super::assert_runs(
        "loop_jumps",
        &rust,
        r#"
        assert_eq!((jump0(),jump1(),jump2()),(95,2,33));
        assert_eq!((early(0),early(1)),(-1,0));
        assert_eq!((steps(0),steps(4)),(0,5));
        assert_eq!(only(4),4);
        assert_eq!(outer(3),26);
    "#,
    );
}

#[test]
fn void_returns_and_effects() {
    let mut rust = String::new();
    for method in [
        "void Empty() {}",
        "void Bare() { return /* done */; }",
        "void Steps(int n) { int x=n++; if(x==0) { for(int i=0;i<n;i++){ if(i==0) return; } } x+=1/x; while(n>1){ n--; if(n==x) return; } }",
        "void Change(int n) => n /= n;",
        "void Effects(int n) { int x=0; x+=++n; n/=x; if(n==1) return; }",
    ] {
        let source = format!("public class C {{ public static {method} }}");
        rust.push_str(&super::transpile(&source).unwrap());
    }
    super::assert_runs(
        "void_methods",
        &rust,
        r#"
        let _: ()=empty();
        bare();
        steps(0); steps(1); steps(3);
        effects(0); change(1);
        assert!(std::panic::catch_unwind(|| change(0)).is_err());
    "#,
    );
    for method in [
        "void F() { if(true) return 1; }",
        "int F() { return; }",
        "void F(void x) {}",
        "void F() { void x; }",
        "void F() => 1;",
        "void F() { int x; x++; }",
        "void F(int x) { return x++; }",
        "void F() { Run(); }",
        "void F(int n) { int x = (void)n; }",
    ] {
        let source = format!("public class C {{ public static {method} }}");
        assert!(super::transpile(&source).is_err(), "{method}");
    }
}
