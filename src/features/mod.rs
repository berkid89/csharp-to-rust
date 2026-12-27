//! C# features this crate translates or refuses.
//!
//! Not a supported API. The module is public so `tests/features.rs` can walk
//! [`features`]. Callers should use [`crate::transpile`].
//!
//! Each child module owns one area: its inventory rows, the check functions,
//! and the emit functions. `crate::check` decides which function runs.
//! Scope and definite assignment stay there, because every feature uses them.
//!
//! A row's status summarizes its valid feature examples: all transpile, all
//! are unsupported, or support is partial. Invalid examples are negative
//! checks and do not affect status. Examples cover the stated scope, not the
//! entire C# language specification. `examples/feature_docs.rs` generates the
//! published inventory in `docs/features.md` from these rows.
//! `refusal` supplies the catch-all error phrase for node kinds listed here.
//! A kind with no row still produces `unsupported statement '{kind}'`.

pub(crate) mod arrays;
pub(crate) mod attributes;
pub(crate) mod calls;
pub(crate) mod control_flow;
pub(crate) mod enums;
pub(crate) mod literals;
pub(crate) mod method;
pub(crate) mod names;
pub(crate) mod operators;
pub(crate) mod scratch;
pub(crate) mod types;
pub(crate) mod variables;

/// Whether a sample is supported, unsupported, or invalid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Expect {
    /// [`crate::analyze_program`] succeeds and [`crate::emit_program`] returns Rust.
    Transpile,
    /// Valid feature usage outside the supported subset; transpilation fails.
    Reject,
    /// Invalid feature usage; transpilation fails without affecting support status.
    Invalid,
}

/// One complete C# program used to check a feature row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sample {
    /// C# source for one class, or a top-level construct the crate refuses.
    pub source: &'static str,
    /// What this program must do.
    pub expect: Expect,
}

/// Support within a feature's documented scope, summarized from valid examples.
///
/// Invalid examples do not affect status. Passing the examples is a regression
/// check, not proof of complete C# conformance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// Every valid feature example transpiles within the stated scope.
    Supported,
    /// Some valid feature examples transpile and others are unsupported.
    Partial,
    /// Every valid feature example is unsupported.
    Unsupported,
}

/// One C# feature a contributor would tick off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Feature {
    /// Short name. When [`nodes`](Feature::nodes) is non-empty, this is the
    /// phrase in the catch-all error: `{name} are not supported`.
    pub name: &'static str,
    /// What the row covers, including the limit when support is partial.
    pub note: &'static str,
    /// Tree-sitter node kinds this row refuses through the catch-all.
    ///
    /// Empty when the feature is accepted, or when a custom error already
    /// names the refusal.
    pub nodes: &'static [&'static str],
    /// Programs that must transpile or must be refused.
    pub samples: &'static [Sample],
}

impl Feature {
    /// Status implied by valid feature examples in [`samples`](Feature::samples).
    ///
    /// # Panics
    ///
    /// Panics when the row has no valid feature examples.
    pub fn status(self) -> Status {
        let mut transpiles = false;
        let mut rejects = false;
        for sample in self.samples {
            match sample.expect {
                Expect::Transpile => transpiles = true,
                Expect::Reject => rejects = true,
                Expect::Invalid => {}
            }
        }
        match (transpiles, rejects) {
            (true, false) => Status::Supported,
            (true, true) => Status::Partial,
            (false, true) => Status::Unsupported,
            (false, false) => panic!("{} has no valid feature examples", self.name),
        }
    }
}

pub(crate) const fn accept(source: &'static str) -> Sample {
    Sample {
        source,
        expect: Expect::Transpile,
    }
}

pub(crate) const fn reject(source: &'static str) -> Sample {
    Sample {
        source,
        expect: Expect::Reject,
    }
}

pub(crate) const fn invalid(source: &'static str) -> Sample {
    Sample {
        source,
        expect: Expect::Invalid,
    }
}

pub(crate) const fn row(
    name: &'static str,
    note: &'static str,
    nodes: &'static [&'static str],
    samples: &'static [Sample],
) -> Feature {
    Feature {
        name,
        note,
        nodes,
        samples,
    }
}

const GROUPS: &[&[Feature]] = &[
    method::ROWS,
    attributes::ROWS,
    names::ROWS,
    types::ROWS,
    variables::ROWS,
    control_flow::ROWS,
    operators::ROWS,
    literals::ROWS,
    enums::ROWS,
];

/// Every tracked C# feature, in checklist order.
pub fn features() -> impl Iterator<Item = &'static Feature> {
    GROUPS.iter().copied().flatten()
}

/// The phrase a catch-all refusal should use for this tree-sitter kind.
pub(crate) fn refusal(kind: &str) -> Option<&'static str> {
    features().find_map(|feature| feature.nodes.contains(&kind).then_some(feature.name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_examples_do_not_change_support_status() {
        const CASES: &[(Feature, Status)] = &[
            (
                row(
                    "example",
                    "Test scope",
                    &[],
                    &[accept("accepted"), invalid("invalid")],
                ),
                Status::Supported,
            ),
            (
                row(
                    "example",
                    "Test scope",
                    &[],
                    &[reject("unsupported"), invalid("invalid")],
                ),
                Status::Unsupported,
            ),
            (
                row(
                    "example",
                    "Test scope",
                    &[],
                    &[
                        accept("accepted"),
                        reject("unsupported"),
                        invalid("invalid"),
                    ],
                ),
                Status::Partial,
            ),
        ];
        for (feature, expected) in CASES {
            assert_eq!(feature.status(), *expected);
        }
    }

    #[test]
    #[should_panic(expected = "has no valid feature examples")]
    fn invalid_examples_alone_cannot_establish_support() {
        const FEATURE: Feature = row("example", "Test scope", &[], &[invalid("invalid")]);
        FEATURE.status();
    }
}
