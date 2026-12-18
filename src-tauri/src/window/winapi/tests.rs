// This module is extern prototypes and constants only -- there is no
// logic to exercise. What CAN break silently is the surface itself:
// a declaration losing its windows gate or its pub(crate) scope.
#[test]
fn every_declaration_is_windows_gated_and_crate_scoped_f16_71() {
    let src = include_str!("../winapi.rs");
    let prod = src.split("#[cfg(test)]").next().unwrap_or("");
    assert!(
        !prod.contains("\n    pub fn ") && !prod.contains("\npub fn "),
        "winapi declarations must stay pub(crate) -- they are not this crate's API"
    );
    assert!(
        prod.contains("#[cfg(not(windows))]"),
        "the non-Windows fallback must exist"
    );
    let extern_blocks = prod.matches("unsafe extern \"system\"").count();
    let windows_gates = prod.matches("#[cfg(windows)]").count();
    assert!(
        extern_blocks > 0 && windows_gates >= extern_blocks,
        "every extern block needs its own windows gate"
    );
}
