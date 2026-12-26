use csharp_to_rust::{
    Error, ErrorCategory, SourcePosition, SourceSpan, analyze_method, transpile, transpile_method,
};

#[test]
fn diagnostics_point_into_original_utf8() {
    let prefix = "public class C {\r\n public static int F() {\r\n /* \u{e9}\u{1f600} */ ";
    for (text, target, category, feature) in [
        ("return true;", "true", ErrorCategory::Type, None),
        ("return 1 + false;", "1 + false", ErrorCategory::Type, None),
        (
            "return F();",
            "F()",
            ErrorCategory::Unsupported,
            Some("invocation_expression"),
        ),
        (
            "do {\r\n } while(false); return 1;",
            "do {\r\n } while(false);",
            ErrorCategory::Unsupported,
            Some("do_statement"),
        ),
        ("return 1 2;", "2", ErrorCategory::Syntax, None),
        ("return 1 + ;", "", ErrorCategory::Syntax, None),
        ("return 1", "", ErrorCategory::Syntax, None),
    ] {
        let source = format!("{prefix}{text}\r\n }}\r\n}}");
        let err = transpile(&source).unwrap_err();
        assert_eq!(err, analyze_method(&source).unwrap_err());
        assert_eq!(err, transpile_method(&source).unwrap_err());
        assert_eq!(err.category(), category, "{err}");
        assert_eq!(err.feature_id(), feature);
        let offset = if target.is_empty() {
            text.trim_end_matches(" ;").len()
        } else {
            text.find(target).unwrap()
        };
        let start = prefix.len() + offset;
        let column = prefix.rsplit('\n').next().unwrap().len() + offset + 1;
        let (line, end_column) = match target.rsplit_once('\n') {
            Some((_, last)) => (4, last.len() + 1),
            None => (3, column + target.len()),
        };
        assert_eq!(
            err.span(),
            Some(SourceSpan {
                start: SourcePosition {
                    byte: start,
                    line: 3,
                    column
                },
                end: SourcePosition {
                    byte: start + target.len(),
                    line,
                    column: end_column
                }
            }),
            "{err}"
        );
        assert_eq!(err.message(), err.to_string());
    }
}

#[test]
fn legacy_messages_still_work() {
    let err = Error::from("unchanged".to_string());
    assert_eq!(err.category(), ErrorCategory::Other);
    assert_eq!(err.span(), None);
    assert_eq!(err.feature_id(), None);
    assert_eq!(err.message(), "unchanged");
    assert_eq!(err.to_string(), "unchanged");
    let err =
        transpile("public class C {\npublic static int F() {\nreturn true;\n}\n}").unwrap_err();
    assert_eq!(
        err.message(),
        "cannot use bool where int is required at line 3, column 8"
    );
}
