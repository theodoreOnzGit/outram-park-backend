//! The rules of the graphical subset (gh:#2173, stage 5). Pure: the canvas
//! asks these functions whether a wire, match or construct is allowed.
//!
//! The subset never inserts a clone, cast, unwrap or conversion. A wire
//! either joins two identical types or is refused.

/// A typed port on a block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Port {
    pub name: String,
    /// The resolved type, e.g. `f64`, `Vec<f64>`, `uom::si::f64::Length`.
    pub ty: String,
}

/// A wire between an output and an input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wire {
    pub from: String,
    pub to: String,
    pub ty: String,
}

/// Why a wire was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WireError {
    TypeMismatch { from_ty: String, to_ty: String },
}

/// Join an output to an input. Only identical types connect.
pub fn connect(output: &Port, input: &Port) -> Result<Wire, WireError> {
    if output.ty == input.ty {
        Ok(Wire {
            from: output.name.clone(),
            to: input.name.clone(),
            ty: output.ty.clone(),
        })
    } else {
        Err(WireError::TypeMismatch {
            from_ty: output.ty.clone(),
            to_ty: input.ty.clone(),
        })
    }
}

/// A Rust construct found in source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Construct {
    Call,
    Literal,
    Arithmetic,
    Return,
    If,
    Match,
    For,
    While,
    Loop,
    Closure,
    TraitObject,
    Other(String),
}

/// How the graphical editor treats a construct.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Support {
    /// Shown as a block and editable.
    Graphical,
    /// Shown greyed out with this reason. The source is left untouched.
    Unsupported { reason: String },
}

/// Classify a construct. Anything outside the subset is `Unsupported`.
pub fn support(construct: &Construct) -> Support {
    match construct {
        Construct::Call
        | Construct::Literal
        | Construct::Arithmetic
        | Construct::Return
        | Construct::If
        | Construct::Match
        | Construct::For
        | Construct::While
        | Construct::Loop => Support::Graphical,
        Construct::Closure => Support::Unsupported {
            reason: "closures are edited in Kvim".to_string(),
        },
        Construct::TraitObject => Support::Unsupported {
            reason: "trait objects are outside the subset".to_string(),
        },
        Construct::Other(what) => Support::Unsupported {
            reason: format!("{what} is edited in Kvim"),
        },
    }
}

/// Whether a `match` covers every variant. Adding a variant makes existing
/// matches incomplete until the new arm is written.
pub fn match_is_complete(variants: &[&str], handled: &[&str]) -> bool {
    variants.iter().all(|v| handled.contains(v))
}

/// Where a wildcard arm is being written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Standard,
    Advanced,
}

/// Why a wildcard arm was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WildcardError {
    OnlyInAdvancedFunctions,
}

/// Permit a `_` arm only under Advanced Functions. The warning it returns
/// must always be shown.
pub fn wildcard_arm(mode: Mode) -> Result<String, WildcardError> {
    match mode {
        Mode::Standard => Err(WildcardError::OnlyInAdvancedFunctions),
        Mode::Advanced => Ok(
            "wildcard arm: any variant added later is silently absorbed here".to_string(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn port(name: &str, ty: &str) -> Port {
        Port {
            name: name.to_string(),
            ty: ty.to_string(),
        }
    }

    #[test]
    fn same_type_ports_connect() {
        let wire = connect(&port("out", "f64"), &port("in", "f64"));
        assert!(wire.is_ok());
    }

    #[test]
    fn mismatched_types_are_refused_without_conversion() {
        assert_eq!(
            connect(&port("out", "f64"), &port("in", "f32")),
            Err(WireError::TypeMismatch {
                from_ty: "f64".to_string(),
                to_ty: "f32".to_string()
            })
        );
        assert!(connect(&port("out", "Vec<f64>"), &port("in", "f64")).is_err());
    }

    #[test]
    fn unsupported_constructs_are_marked_not_rewritten() {
        let closure = support(&Construct::Closure);
        assert!(matches!(closure, Support::Unsupported { .. }));
        let other = support(&Construct::Other("async block".to_string()));
        assert!(matches!(other, Support::Unsupported { .. }));
        assert_eq!(support(&Construct::If), Support::Graphical);
    }

    #[test]
    fn match_is_complete_only_with_every_variant_handled() {
        let variants = ["Low", "High", "Off"];
        assert!(match_is_complete(&variants, &["Low", "High", "Off"]));
        // A variant added later is not handled, so the match is incomplete.
        assert!(!match_is_complete(&variants, &["Low", "High"]));
        assert!(!match_is_complete(&["Low", "High", "Off", "Mid"], &["Low", "High", "Off"]));
    }

    #[test]
    fn wildcard_arm_needs_advanced_mode_and_warns() {
        assert_eq!(
            wildcard_arm(Mode::Standard),
            Err(WildcardError::OnlyInAdvancedFunctions)
        );
        let warning = wildcard_arm(Mode::Advanced);
        assert!(matches!(&warning, Ok(text) if text.contains("wildcard")));
    }
}
