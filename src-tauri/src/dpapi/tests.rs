use super::*;

#[test]
fn base64_round_trips_arbitrary_bytes() {
    for case in [
        &b""[..],
        b"a",
        b"ab",
        b"abc",
        b"abcd",
        &[0u8, 255, 128, 7][..],
    ] {
        let encoded = base64(case);
        assert_eq!(unbase64(&encoded).as_deref(), Some(case), "case {case:?}");
    }
}

#[test]
fn base64_output_matches_rfc4648_standard_padding() {
    // Pins the exact wire format (RFC 4648 §4, standard alphabet with `=`
    // padding). This is the contract the crate swap must preserve: if a
    // refactor to `base64::engine::general_purpose::STANDARD` produced even
    // one differing byte, this fails.
    assert_eq!(base64(b""), "");
    assert_eq!(base64(b"f"), "Zg==");
    assert_eq!(base64(b"fo"), "Zm8=");
    assert_eq!(base64(b"foo"), "Zm9v");
    assert_eq!(base64(b"foob"), "Zm9vYg==");
    assert_eq!(base64(b"fooba"), "Zm9vYmE=");
    assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    // Non-ASCII inputs must round-trip byte-for-byte too.
    let bytes = "مرحبا 🎤".as_bytes();
    assert_eq!(unbase64(&base64(bytes)).as_deref(), Some(bytes));
}

#[test]
fn an_empty_secret_is_left_alone() {
    assert_eq!(protect(""), "");
    assert_eq!(unprotect(""), "");
}

#[test]
fn a_plaintext_value_passes_through_unprotect_unchanged() {
    assert_eq!(unprotect("gsk_live_plaintext"), "gsk_live_plaintext");
}

#[test]
fn try_unprotect_reports_which_case_it_hit() {
    assert_eq!(
        try_unprotect("gsk_live_plaintext"),
        Unprotected::Plaintext("gsk_live_plaintext".to_string())
    );
    // A dpapi: blob that is not valid base64 cannot be decrypted here.
    assert_eq!(try_unprotect("dpapi:!!!not-base64!!!"), Unprotected::Failed);
}

#[test]
fn try_protect_leaves_empty_and_already_sealed_values_alone() {
    assert_eq!(try_protect(""), Ok(String::new()));
    assert_eq!(try_protect("dpapi:abc"), Ok("dpapi:abc".to_string()));
}

#[test]
fn protecting_twice_does_not_double_wrap() {
    let once = protect("secret");
    let twice = protect(&once);
    assert_eq!(once, twice);
}

#[cfg(windows)]
#[test]
fn a_sealed_blob_requires_the_app_entropy_fs_905() {
    // FS-905: without per-app entropy, ANY process running as the same
    // user on the same machine could CryptUnprotectData the stored key
    // blobs. The seal must bind the app's entropy so a no-entropy
    // unseal of the raw blob fails.
    let plaintext = b"gsk_entropy_proof_key";
    let blob = imp::protect(plaintext).expect("DPAPI protect succeeds on Windows");

    use windows::Win32::Foundation::{LocalFree, HLOCAL};
    use windows::Win32::Security::Cryptography::{CryptUnprotectData, CRYPT_INTEGER_BLOB};
    unsafe {
        let input = CRYPT_INTEGER_BLOB {
            cbData: blob.len() as u32,
            pbData: blob.as_ptr() as *mut u8,
        };
        let mut out = CRYPT_INTEGER_BLOB::default();
        let no_entropy = CryptUnprotectData(&input, None, None, None, None, 0, &mut out);
        assert!(
            no_entropy.is_err(),
            "a blob sealed with the app entropy must NOT unseal without it"
        );
        if no_entropy.is_ok() {
            let _ = LocalFree(HLOCAL(out.pbData as *mut _));
        }
    }

    let sealed = format!("{PREFIX}{}", base64(&blob));
    assert_eq!(
        try_unprotect(&sealed),
        Unprotected::Decrypted("gsk_entropy_proof_key".to_string()),
        "the app's own unseal path still round-trips with the entropy"
    );
}

#[cfg(windows)]
#[test]
fn dpapi_protect_and_unprotect_round_trip() {
    let plaintext = "gsk_test_api_key_secret_value_12345";
    let protected = try_protect(plaintext).expect("try_protect should succeed on Windows");
    assert!(protected.starts_with(PREFIX));
    assert_ne!(protected, plaintext);

    let unprotect_res = try_unprotect(&protected);
    assert_eq!(unprotect_res, Unprotected::Decrypted(plaintext.to_string()));

    let infallible_unprotected = unprotect(&protected);
    assert_eq!(infallible_unprotected, plaintext);
}

#[cfg(windows)]
#[test]
fn seal_fresh_plaintext_encrypts_even_a_value_that_looks_already_sealed() {
    // A user's own key can happen to start with the literal text
    // "dpapi:" -- that is not proof it is an already-sealed blob. Unlike
    // try_protect, this must always encrypt non-empty input.
    // seal_fresh_plaintext consults FORCE_SEAL_FAILURE, so this test must
    // hold the shared guard or a concurrent config test's flag window
    // fails the expect below.
    let _guard = SEAL_TEST_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let looks_sealed = "dpapi:not_actually_a_blob_just_my_password";
    let result = seal_fresh_plaintext(looks_sealed).expect("should succeed on Windows");
    assert_ne!(
        result, looks_sealed,
        "must not pass the literal text through"
    );
    assert_eq!(
        unprotect(&result),
        looks_sealed,
        "must decrypt back to the original text"
    );
}

#[test]
fn seal_fresh_plaintext_leaves_empty_alone() {
    assert_eq!(seal_fresh_plaintext(""), Ok(String::new()));
}

#[test]
fn the_invalid_utf8_path_zeroizes_the_decrypted_buffer_f16_74() {
    let src = include_str!("../dpapi.rs");
    // Production region only. A plain split on "#[cfg(test)]" would cut at
    // the test-only FORCE_SEAL_FAILURE static, far above try_unprotect --
    // so anchor on the tests module itself (F17-L2 C3).
    let prod = src.split("#[cfg(test)]\nmod tests").next().unwrap_or(src);
    assert!(
        prod.contains("let blob = Zeroizing::new(raw_blob);"),
        "the ciphertext blob must be zeroed on drop"
    );
    assert!(
        prod.contains("e.into_bytes()"),
        "the failed-utf8 error path must take the buffer back"
    );
    assert!(
        prod.contains("bytes.zeroize();"),
        "the decrypted buffer must be zeroed before drop"
    );
}

#[cfg(windows)]
#[test]
fn try_unprotect_fails_cleanly_on_a_blob_of_invalid_utf8_f16_74() {
    // A blob this module seals is always valid UTF-8; a foreign or
    // corrupted one may not be. Pins Failed on that path (the zeroizing
    // itself is source-pinned by the test above).
    let blob = imp::protect(&[0xff_u8, 0xfe, 0x00, 0xda]).expect("DPAPI protects arbitrary bytes");
    let sealed_bad = format!("{PREFIX}{}", base64(&blob));
    assert_eq!(try_unprotect(&sealed_bad), Unprotected::Failed);
}

#[cfg(windows)]
#[test]
fn try_unprotect_fails_cleanly_on_a_corrupted_blob() {
    // A well-formed blob this account cannot decrypt (roamed profile,
    // flipped byte) must land in Failed -- the branch that keeps the
    // original bytes on disk instead of erasing the key. The final byte is
    // inside the blob's integrity data, so the flip always fails
    // CryptUnprotectData.
    let sealed = try_protect("corruption target").expect("try_protect should succeed on Windows");
    let payload = sealed
        .strip_prefix(PREFIX)
        .expect("sealed values carry the prefix");
    let mut blob = unbase64(payload).expect("sealed values are valid base64");
    let last = blob.len() - 1;
    blob[last] ^= 0xff;
    let corrupted = format!("{PREFIX}{}", base64(&blob));
    assert_eq!(try_unprotect(&corrupted), Unprotected::Failed);
}
