//! Tests of the calculations with the examples of the standards. What scripts get is compared with another
//! program in `script/tests/crypto.rs`.

use super::*;

fn bytes(hex: &str) -> Vec<u8> {
    let digits: Vec<_> = hex.chars().filter_map(|digit| digit.to_digit(16)).collect();
    let pairs = digits.chunks(2);
    pairs.map(|pair| (pair[0] << 4 | pair[1]) as u8).collect()
}

fn task(name: &str, kind: &str, numbers: &[u32], parts: &[&[u8]]) -> Task {
    Task {
        name: name.into(),
        kind: kind.into(),
        numbers: numbers.into(),
        parts: parts.iter().map(|part| part.to_vec()).collect(),
    }
}

fn run(name: &str, kind: &str, numbers: &[u32], parts: &[&[u8]]) -> Answer {
    task(name, kind, numbers, parts).run()
}

#[test]
fn keys_are_wrapped_like_in_the_standard() {
    // RFC 3394, 4.1, 4.2 and 4.6
    let key = bytes("000102030405060708090A0B0C0D0E0F101112131415161718191A1B1C1D1E1F");
    let data = bytes("00112233445566778899AABBCCDDEEFF000102030405060708090A0B0C0D0E0F");
    for (size, length, wanted) in [
        (16, 16, "1FA68B0A8112B447AEF34BD8FB5A7B829D3E862371D2CFE5"),
        (24, 16, "96778B25AE6CA435F92B5B97C050AED2468AB8A17AD84E5D"),
        (
            32,
            32,
            "28C9F404C4B810F4CBCCB35CFB87F8263F5786E2D80ED326CBC7F0E71A99F43BFB988B9B7A02DD21",
        ),
    ] {
        let (key, data) = (&key[..size], &data[..length]);
        let wrapped = wrap(key, data).unwrap();
        assert_eq!(wrapped, bytes(wanted));
        assert_eq!(unwrap(key, &wrapped).unwrap(), data);
        for place in 0..wrapped.len() {
            let mut changed = wrapped.clone();
            changed[place] ^= 1;
            assert_eq!(unwrap(key, &changed), Err(FAILED), "{place}");
        }
    }
    assert!(wrap(&key, &data[..8]).is_err() && wrap(&key, &data[..20]).is_err());
    assert!(unwrap(&key, &data[..16]).is_err() && unwrap(&key, &data[..23]).is_err());
}

#[test]
fn data_is_locked_like_in_the_standard() {
    // The examples 4, 5 and 6 of GCM only differ in what they start with.
    let key = bytes("feffe9928665731c6d6a8f9467308308");
    let data = bytes(
        "d9313225f88406e5a55909c5aff5269a86a7a9531534f7da2e4c303d8a318a72
         1c3c0c95956809532fcf0e2449a6b525b16aedf5aa0de657ba637b39",
    );
    let around = bytes("feedfacedeadbeeffeedfacedeadbeefabaddad2");
    let long = "9313225df88406e555909c5aff5269aa6a7a9538534f7da1e4c303d2a318a728
                c3c0c95156809539fcf0e2429a6b525416aedbf5a0de6a57a637b39b";
    for (start, tag, first) in [
        (
            "cafebabefacedbaddecaf888",
            "5bc94fbc3221a5db94fae95ae7121a47",
            "42831ec2",
        ),
        (
            "cafebabefacedbad",
            "3612d2e79e3b0785561be14aaca2fccb",
            "61353b4c",
        ),
        (long, "619cc5aefffe0bfa462af43c1699d050", "8ce24998"),
    ] {
        let start = bytes(start);
        let locked = lock(&key, &start, &around, &data, 16).unwrap();
        assert_eq!(locked[..4], bytes(first));
        assert_eq!(locked[data.len()..], bytes(tag));
        // Both ways to do this have to agree.
        let own = Lock::new(&key, &start).unwrap();
        assert_eq!(
            own.tag(&around, &locked[..data.len()]).unwrap()[..],
            bytes(tag)
        );
        for length in [16, 12, 4] {
            let short = &locked[..data.len() + length];
            assert_eq!(unlock(&key, &start, &around, short, length).unwrap(), data);
            for place in [0, data.len() - 1, data.len(), short.len() - 1] {
                let mut changed = short.to_vec();
                changed[place] ^= 0x80;
                let result = unlock(&key, &start, &around, &changed, length);
                assert_eq!(result, Err(FAILED), "{length} {place}");
            }
            assert!(unlock(&key, &start, &around[1..], short, length).is_err());
        }
        assert_eq!(unlock(&key, &start, &around, &[1; 3], 16), Err(FAILED));
    }
    assert!(lock(&key, &[], &around, &data, 16).is_err());
}

#[test]
fn counters_start_again_after_the_highest_number() {
    // NIST SP 800-38A, F.5.1
    let key = bytes("2b7e151628aed2a6abf7158809cf4f3c");
    let start = block(&bytes("f0f1f2f3f4f5f6f7f8f9fafbfcfdfeff")).unwrap();
    let mut data = bytes("6bc1bee22e409f96e93d7e117393172a");
    count(&key, start, 128, &mut data).unwrap();
    assert_eq!(data, bytes("874d6191b620e3261bef6864990db6ce"));

    // What is under each number, one after another
    let mask = |start: Block| encrypt_block(&key, start).unwrap();
    let with_end = |end: u8| {
        let mut start = start;
        start[15] = end;
        start
    };
    let mut data = [0; 40];
    count(&key, with_end(0xfe), 4, &mut data).unwrap();
    let wanted = [
        mask(with_end(0xfe)),
        mask(with_end(0xff)),
        mask(with_end(0xf0)),
    ]
    .concat();
    assert_eq!(data[..], wanted[..40]);
    assert!(count(&key, start, 1, &mut data[..32]).is_ok());
    assert!(count(&key, start, 1, &mut data).is_err(), "too much");
    assert!(count(&key, start, 0, &mut data).is_err());
    assert!(count(&key, start, 129, &mut data).is_err());
}

/// One key of each kind, the way that it is written down.
fn some_keys() -> Vec<(&'static str, Vec<Vec<u8>>)> {
    let secret = |size: usize| -> Vec<u8> { (0..size as u8).collect() };
    let curves = [
        ("P-256", 32),
        ("P-384", 48),
        ("P-521", 66),
        ("X25519", 32),
        ("Ed25519", 32),
    ];
    let keys = curves.into_iter().map(|(kind, size)| {
        let key = run("private key", kind, &[], &[&secret(size)]);
        (kind, key.unwrap())
    });
    let rsa = run("generate", "RSA", &[2048], &[]).unwrap();
    keys.chain([("RSA", rsa)]).collect()
}

#[test]
fn keys_can_be_written_and_read() {
    for (kind, key) in some_keys() {
        let parts = slices(&key);
        let public = if kind == "RSA" {
            &parts[..2]
        } else {
            &parts[1..]
        };
        let private = run("write private", kind, &[], &parts).unwrap().remove(0);
        let open = run("write public", kind, &[], public).unwrap().remove(0);
        assert_eq!(run("read private", kind, &[], &[&private]).unwrap(), key);
        assert_eq!(run("read public", kind, &[], &[&open]).unwrap(), public);
        for other in ["P-256", "P-384", "X25519", "Ed25519", "RSA", "P-1"] {
            if other != kind {
                assert!(run("read private", other, &[], &[&private]).is_err());
                assert!(run("read public", other, &[], &[&open]).is_err());
            }
        }
        // Nothing may be missing or come after it.
        for end in 0..private.len() {
            assert!(run("read private", kind, &[], &[&private[..end]]).is_err());
        }
        for end in 0..open.len() {
            assert!(run("read public", kind, &[], &[&open[..end]]).is_err());
        }
        assert!(run("read private", kind, &[], &[&[&private[..], &[0]].concat()]).is_err());
        assert!(run("read public", kind, &[], &[&[&open[..], &[0]].concat()]).is_err());
    }
}

#[test]
fn damaged_keys_are_no_problem() {
    for (kind, key) in some_keys() {
        let parts = slices(&key);
        let private = formats::write_private(kind, &parts).unwrap();
        for place in 0..private.len() {
            for change in [1, 0x80, 0xff] {
                let mut changed = private.clone();
                changed[place] ^= change;
                // Whether this is a key only matters if it can be read.
                if let Some(parts) = formats::read_private(kind, &changed)
                    && kind != "RSA"
                    && let Ok(read) = whole_private_key(kind, &slices(&parts))
                {
                    assert_eq!(read[1], point_of(kind, &read[0]).unwrap());
                }
            }
        }
    }
    let [mut rsa] = ["RSA"].map(|kind| run("generate", kind, &[2048], &[]).unwrap());
    assert!(rsa_pair(&slices(&rsa)).is_ok());
    rsa[3][5] ^= 1;
    assert_eq!(rsa_pair(&slices(&rsa)).err(), Some(WRONG_KEY));
}

#[test]
fn only_whole_points_and_real_numbers_are_keys() {
    let point = point_of("P-256", &[7; 32]).unwrap();
    assert_eq!(
        run("public key", "P-256", &[], &[&point]),
        Ok(vec![point.clone()])
    );
    let short = [&[2 | point[64] & 1], &point[1..33]].concat();
    assert_eq!(run("public key", "P-256", &[], &[&short]), Err(WRONG_KEY));
    let rsa = |number: &str| {
        let start = "301a300d06092a864886f70d010101050003090030060201";
        formats::read_public("RSA", &bytes(&format!("{start}{number}020103")))
    };
    assert_eq!(rsa("71"), Some(vec![vec![0x71], vec![3]]));
    // This one is negative.
    assert_eq!(rsa("81"), None);
}

#[test]
fn some_programs_say_less_about_keys() {
    // Without the point, and without what usually follows the name of RSA.
    let secret = [7; 32];
    let der = [
        &bytes("3041020100301306072a8648ce3d020106082a8648ce3d030107042730250201010420")[..],
        &secret,
    ]
    .concat();
    let key = run("read private", "P-256", &[], &[&der]).unwrap();
    assert_eq!(key, [secret.to_vec(), point_of("P-256", &secret).unwrap()]);
    let rsa = run("generate", "RSA", &[2048], &[]).unwrap();
    let whole = formats::write_public("RSA", &slices(&rsa[..2])).unwrap();
    let name = bytes("300d06092a864886f70d0101010500");
    let place = whole
        .windows(name.len())
        .position(|part| part == name)
        .unwrap();
    let mut short = whole.clone();
    short.drain(place + 13..place + 15);
    short[place + 1] -= 2;
    short[3] -= 2;
    assert_eq!(formats::read_public("RSA", &short).unwrap(), rsa[..2]);
}

#[test]
fn hashes_of_other_sizes_fit_to_curves() {
    let size = &digest::SHA256;
    let fit = |hash: &[u8]| fitting(hash, size).unwrap().as_ref().to_vec();
    assert_eq!(fit(&[1; 20]), [vec![0; 12], vec![1; 20]].concat());
    let long: Vec<u8> = (0..64).collect();
    assert_eq!(fit(&long), long[..32]);
}

#[test]
fn only_long_calculations_happen_elsewhere() {
    let is_slow = |name, kind, numbers: &[u32]| task(name, kind, numbers, &[]).is_slow();
    assert!(is_slow("generate", "RSA", &[2048]) && !is_slow("generate", "P-256", &[]));
    let derive = "derive from password";
    assert!(is_slow(derive, "SHA-256", &[600_000, 32]));
    assert!(is_slow(derive, "SHA-256", &[u32::MAX, u32::MAX]));
    assert!(is_slow(derive, "SHA-1", &[100, 1 << 20]) && !is_slow(derive, "SHA-1", &[1000, 32]));
}

#[test]
fn what_makes_no_sense_is_an_error() {
    let small = [&[0x81; 200][..], &[1, 0, 1]];
    let data: &[u8] = b"data";
    let with_key = [data, data, small[0], small[1]];
    assert_eq!(
        run("check with RSA", "SHA-256", &[32], &with_key),
        Err(TOO_SMALL)
    );
    assert_eq!(run("encrypt", "SHA-256", &[], &with_key), Err(TOO_SMALL));
    for (name, kind, numbers, parts) in [
        ("generate", "RSA", &[1024][..], &[][..]),
        ("generate", "P-1", &[], &[]),
        ("hash", "MD5", &[], &[data]),
        ("eat", "", &[], &[data]),
        ("lock", "", &[], &[data]),
        ("sign", "X25519", &[], &[data, data, data]),
    ] {
        let result = run(name, kind, numbers, parts);
        assert!(matches!(result, Err(NotSupported(_))), "{name} {kind}");
    }
    let password = |rounds, length| derive_from_password("SHA-1", data, data, rounds, length);
    assert!(password(0, 20).is_err() && password(1, u32::MAX).is_err());
    assert_eq!(password(1, 0), Ok(Vec::new()));
}

#[test]
fn only_the_secret_opens_what_was_sealed() {
    let (one, other) = (new_secret().unwrap(), new_secret().unwrap());
    let sealed = seal(&one, b"a key").unwrap();
    assert_eq!(unseal(&one, &sealed).unwrap(), b"a key");
    assert_ne!(sealed, seal(&one, b"a key").unwrap());
    assert_eq!(unseal(&other, &sealed), None);
    for at in 0..sealed.len() {
        let mut changed = sealed.clone();
        changed[at] ^= 1;
        assert_eq!(unseal(&one, &changed), None);
        assert_eq!(unseal(&one, &sealed[..at]), None);
    }
}
