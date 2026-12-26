use csharp_to_rust::features::{Expect, Status};

#[test]
fn feature_inventory_matches_each_sample() {
    let mut names = std::collections::HashSet::new();
    let mut nodes = std::collections::HashSet::new();
    for feature in csharp_to_rust::features::features() {
        assert!(
            names.insert(feature.name),
            "duplicate feature {}",
            feature.name
        );
        assert!(
            !feature.note.is_empty(),
            "{} has an empty note",
            feature.name
        );
        assert!(
            !feature.samples.is_empty(),
            "{} has no samples",
            feature.name
        );
        assert!(
            feature
                .samples
                .iter()
                .any(|sample| sample.expect != Expect::Invalid),
            "{} has no valid feature examples",
            feature.name
        );
        if !feature.nodes.is_empty() {
            assert_eq!(
                feature.status(),
                Status::Unsupported,
                "{} lists node kinds but is not unsupported",
                feature.name
            );
        }
        for node in feature.nodes {
            assert!(
                nodes.insert(*node),
                "duplicate node {node} on {}",
                feature.name
            );
        }
        for sample in feature.samples {
            let result = csharp_to_rust::analyze_program(sample.source)
                .map(|program| csharp_to_rust::emit_program(&program));
            match sample.expect {
                Expect::Transpile => assert!(
                    result.is_ok(),
                    "{} ({:?}) should transpile `{}`: {}",
                    feature.name,
                    feature.status(),
                    sample.source,
                    result.unwrap_err()
                ),
                Expect::Reject | Expect::Invalid => assert!(
                    result.is_err(),
                    "{} ({:?}) should reject `{}` but produced:\n{}",
                    feature.name,
                    feature.status(),
                    sample.source,
                    result.unwrap()
                ),
            }
        }
    }
}
