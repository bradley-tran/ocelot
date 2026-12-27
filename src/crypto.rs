//! What scripts can have encrypted, signed and derived. The calculations are those of `aws-lc-rs`, which
//! Ocelot also uses for its connections. This only adds what that leaves out: other sizes of numbers in
//! AES-GCM, counters in AES-CTR that start again, and AES-KW with keys of all sizes.
//!
//! Nothing here remembers a key. It comes as a list of its parts every time, see [`formats::Parts`].

use std::io;
use std::num::NonZeroU32;

use aws_lc_rs::aead::{self, Aad, LessSafeKey, Nonce};
use aws_lc_rs::agreement::{self, PrivateKey};
use aws_lc_rs::cipher::{
    self, DecryptingKey, DecryptionContext, EncryptingKey, EncryptionContext,
    PaddedBlockDecryptingKey, PaddedBlockEncryptingKey, UnboundCipherKey,
};
use aws_lc_rs::constant_time::verify_slices_are_equal;
use aws_lc_rs::digest::{self, Digest};
use aws_lc_rs::encoding::{AsBigEndian, AsDer, EcPrivateKeyBin};
use aws_lc_rs::rand::{self, SystemRandom};
use aws_lc_rs::rsa::{
    KeyPair as RsaKeyPair, KeyPairComponents, KeySize, OAEP_SHA1_MGF1SHA1, OAEP_SHA256_MGF1SHA256,
    OAEP_SHA384_MGF1SHA384, OAEP_SHA512_MGF1SHA512, OaepAlgorithm, OaepPrivateDecryptingKey,
    OaepPublicEncryptingKey, PrivateDecryptingKey, PublicEncryptingKey, PublicKeyComponents,
    RsaParameters, RsaPssSaltLength, RsaSignaturePadding,
};
use aws_lc_rs::signature::{
    self, ECDSA_P256_SHA256_FIXED, ECDSA_P256_SHA256_FIXED_SIGNING, ECDSA_P384_SHA384_FIXED,
    ECDSA_P384_SHA384_FIXED_SIGNING, ECDSA_P521_SHA512_FIXED, ECDSA_P521_SHA512_FIXED_SIGNING,
    EcdsaKeyPair, Ed25519KeyPair, KeyPair as _, RsaSignatureEncoding, UnparsedPublicKey,
};
use aws_lc_rs::{hkdf, hmac, pbkdf2};

mod formats;
#[cfg(test)]
mod tests;

/// What cannot be done, and why. Scripts get an error with the name of these.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Problem {
    /// The key is no good.
    Data(&'static str),
    /// It went wrong, for example because something was changed on its way.
    Operation(&'static str),
    NotSupported(&'static str),
}
use Problem::{Data, NotSupported, Operation};

/// The results. Questions with a yes for an answer give a single empty one, and nothing for a no.
pub type Answer = Result<Vec<Vec<u8>>, Problem>;

/// Something to calculate.
pub struct Task {
    pub name: String,
    /// What kind of hash or key it is about.
    pub kind: String,
    pub numbers: Vec<u32>,
    pub parts: Vec<Vec<u8>>,
}

/// What Ocelot itself seals things with.
pub type Secret = [u8; 32];

const WRONG_KEY: Problem = Data("This is not a valid key");
const WRONG_SIZE: Problem = Data("A key like this does not have that size");
const FAILED: Problem = Operation("The data or the key is wrong");
const TOO_SMALL: Problem = NotSupported("RSA keys with less than 2048 bits are not supported");

const AES_BLOCK: usize = 16;
type Block = [u8; AES_BLOCK];

impl Task {
    /// Whether nobody should have to wait for this.
    pub fn is_slow(&self) -> bool {
        const MANY_ROUNDS: u64 = 20_000;
        match (self.name.as_str(), self.numbers.as_slice()) {
            ("generate", _) => self.kind == "RSA",
            // Each round only gives as much as the hash has.
            ("derive from password", [rounds, length]) => {
                u64::from(*rounds) * u64::from(length / 20 + 1) > MANY_ROUNDS
            }
            _ => false,
        }
    }

    pub fn run(&self) -> Answer {
        let kind = self.kind.as_str();
        let parts: Vec<_> = self.parts.iter().map(Vec::as_slice).collect();
        let one = |result: Vec<u8>| Ok(vec![result]);
        match (self.name.as_str(), &*parts, &*self.numbers) {
            ("hash", [data], _) => one(digest::digest(hash(kind)?, data).as_ref().to_vec()),
            ("sign with secret", [key, data], _) => {
                let key = hmac::Key::new(keyed_hash(kind)?, key);
                one(hmac::sign(&key, data).as_ref().to_vec())
            }
            ("check with secret", [key, signature, data], _) => {
                let key = hmac::Key::new(keyed_hash(kind)?, key);
                Ok(yes(hmac::verify(&key, data, signature).is_ok()))
            }

            ("lock", [key, start, around, data], [tag]) => {
                one(lock(key, start, around, data, *tag as usize)?)
            }
            ("unlock", [key, start, around, data], [tag]) => {
                one(unlock(key, start, around, data, *tag as usize)?)
            }
            ("chain", [key, start, data], _) => one(chain(key, start, data)?),
            ("unchain", [key, start, data], _) => one(unchain(key, start, data)?),
            ("count", [key, start, data], [length]) => {
                let mut data = data.to_vec();
                count(key, block(start)?, *length, &mut data)?;
                one(data)
            }
            ("wrap", [key, data], _) => one(wrap(key, data)?),
            ("unwrap", [key, data], _) => one(unwrap(key, data)?),

            ("derive from password", [password, salt], [rounds, length]) => one(
                derive_from_password(kind, password, salt, *rounds, *length)?,
            ),
            ("derive", [secret, salt, purpose], [length]) => {
                one(derive(kind, secret, salt, purpose, *length as usize)?)
            }
            ("agree", [secret, _, other], _) => {
                let secret = private_key(kind, secret)?;
                let other = agreement::UnparsedPublicKey::new(secret.algorithm(), other);
                agreement::agree(&secret, other, FAILED, |shared| one(shared.to_vec()))
            }

            ("sign", [secret, point, data], _) => one(sign(kind, secret, point, data)?),
            ("check", [point, signature, data], _) => check(kind, point, signature, data),
            ("sign with RSA", [data, key @ ..], salt) => {
                one(sign_rsa(kind, salt.first(), &rsa_pair(key)?, data)?)
            }
            ("check with RSA", [signature, data, n, e], salt) => {
                let key = PublicKeyComponents { n, e };
                check_rsa(kind, salt.first(), key, signature, data)
            }
            ("encrypt", [data, label, key @ ..], _) => one(encrypt(kind, label, key, data)?),
            ("decrypt", [data, label, key @ ..], _) => one(decrypt(kind, label, key, data)?),

            ("generate", _, [bits, ..]) if kind == "RSA" => {
                let size = match bits {
                    2048 => KeySize::Rsa2048,
                    3072 => KeySize::Rsa3072,
                    4096 => KeySize::Rsa4096,
                    8192 => KeySize::Rsa8192,
                    _ => return Err(NotSupported("RSA keys of this size are not supported")),
                };
                let made = RsaKeyPair::generate(size).and_then(|pair| pair.as_der());
                let made = made.map_err(|_| FAILED)?;
                formats::read_private(kind, made.as_ref()).ok_or(FAILED)
            }
            ("generate", _, _) => generate(kind),
            ("public key", parts, _) => public_key(kind, parts),
            ("private key", parts, _) => whole_private_key(kind, parts),
            ("read public", [der], _) => {
                let parts = formats::read_public(kind, der).ok_or(WRONG_KEY)?;
                public_key(kind, &slices(&parts))
            }
            ("read private", [der], _) => {
                let parts = formats::read_private(kind, der).ok_or(WRONG_KEY)?;
                whole_private_key(kind, &slices(&parts))
            }
            ("write public", parts, _) => one(formats::write_public(kind, parts).ok_or(WRONG_KEY)?),
            ("write private", parts, _) => {
                one(formats::write_private(kind, parts).ok_or(WRONG_KEY)?)
            }
            _ => Err(NotSupported("This is not supported")),
        }
    }
}

pub fn new_secret() -> io::Result<Secret> {
    let mut secret = [0; 32];
    rand::fill(&mut secret).map_err(|_| io::Error::other("there is no randomness"))?;
    Ok(secret)
}

/// Makes something unreadable for everybody who does not have the secret.
pub fn seal(secret: &Secret, data: &[u8]) -> Option<Vec<u8>> {
    let mut start = [0; aead::NONCE_LEN];
    rand::fill(&mut start).ok()?;
    let sealed = lock(secret, &start, &[], data, AES_BLOCK).ok()?;
    Some([&start[..], &sealed].concat())
}

/// Gives nothing if it was sealed with another secret or changed since then.
pub fn unseal(secret: &Secret, sealed: &[u8]) -> Option<Vec<u8>> {
    let (start, sealed) = sealed.split_at_checked(aead::NONCE_LEN)?;
    unlock(secret, start, &[], sealed, AES_BLOCK).ok()
}

fn slices(parts: &[Vec<u8>]) -> Vec<&[u8]> {
    parts.iter().map(Vec::as_slice).collect()
}

fn yes(is_so: bool) -> Vec<Vec<u8>> {
    if is_so { vec![Vec::new()] } else { Vec::new() }
}

fn hash(name: &str) -> Result<&'static digest::Algorithm, Problem> {
    Ok(match name {
        "SHA-1" => &digest::SHA1_FOR_LEGACY_USE_ONLY,
        "SHA-256" => &digest::SHA256,
        "SHA-384" => &digest::SHA384,
        "SHA-512" => &digest::SHA512,
        _ => return Err(NotSupported("This hash is not supported")),
    })
}

fn keyed_hash(name: &str) -> Result<hmac::Algorithm, Problem> {
    Ok(match name {
        "SHA-1" => hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY,
        "SHA-256" => hmac::HMAC_SHA256,
        "SHA-384" => hmac::HMAC_SHA384,
        "SHA-512" => hmac::HMAC_SHA512,
        _ => return Err(NotSupported("This hash is not supported")),
    })
}

// === AES ===

fn aes(key: &[u8]) -> Result<UnboundCipherKey, Problem> {
    let algorithm = match key.len() {
        16 => &cipher::AES_128,
        24 => &cipher::AES_192,
        32 => &cipher::AES_256,
        _ => return Err(WRONG_SIZE),
    };
    UnboundCipherKey::new(algorithm, key).map_err(|_| FAILED)
}

fn block(bytes: &[u8]) -> Result<Block, Problem> {
    let wrong = |_| Operation("What it starts with has to have 16 bytes");
    bytes.try_into().map_err(wrong)
}

/// AES-CBC, where each block changes the next one.
fn chain(key: &[u8], start: &[u8], data: &[u8]) -> Result<Vec<u8>, Problem> {
    let start = EncryptionContext::Iv128(block(start)?.into());
    let mut data = data.to_vec();
    PaddedBlockEncryptingKey::cbc_pkcs7(aes(key)?)
        .and_then(|key| key.less_safe_encrypt(&mut data, start))
        .map_err(|_| FAILED)?;
    Ok(data)
}

fn unchain(key: &[u8], start: &[u8], data: &[u8]) -> Result<Vec<u8>, Problem> {
    let start = DecryptionContext::Iv128(block(start)?.into());
    let mut data = data.to_vec();
    let key = PaddedBlockDecryptingKey::cbc_pkcs7(aes(key)?).map_err(|_| FAILED)?;
    let length = key.decrypt(&mut data, start).map_err(|_| FAILED)?.len();
    data.truncate(length);
    Ok(data)
}

/// AES-CTR, which gives each block a number. Only the last bits of it count up, and start at zero again
/// after the highest number.
fn count(key: &[u8], start: Block, bits: u32, data: &mut [u8]) -> Result<(), Problem> {
    if !(1..=128).contains(&bits) {
        return Err(Operation("The counter has to have 1 to 128 bits"));
    }
    let start = u128::from_be_bytes(start);
    let highest = u128::MAX >> (128 - bits);
    let blocks = data.len().div_ceil(AES_BLOCK) as u128;
    if blocks > 0 && blocks - 1 > highest {
        return Err(Operation("There is too much data for this counter"));
    }
    let key = EncryptingKey::ctr(aes(key)?).map_err(|_| FAILED)?;
    let run = |start: u128, data: &mut [u8]| {
        let start = EncryptionContext::Iv128(start.to_be_bytes().into());
        let result = key.less_safe_encrypt(data, start);
        result.map(drop).map_err(|_| FAILED)
    };
    let left = highest - (start & highest);
    let first = usize::try_from(left)
        .ok()
        .and_then(|left| left.checked_add(1)?.checked_mul(AES_BLOCK));
    let first = first.map_or(data.len(), |first| first.min(data.len()));
    let (first, rest) = data.split_at_mut(first);
    run(start, first)?;
    if rest.is_empty() {
        return Ok(());
    }
    run(start & !highest, rest)
}

fn gcm(key: &[u8]) -> Result<LessSafeKey, Problem> {
    let algorithm = match key.len() {
        16 => &aead::AES_128_GCM,
        24 => &aead::AES_192_GCM,
        32 => &aead::AES_256_GCM,
        _ => return Err(WRONG_SIZE),
    };
    let key = aead::UnboundKey::new(algorithm, key).map_err(|_| FAILED)?;
    Ok(LessSafeKey::new(key))
}

/// AES-GCM, with a tag after the data that shows whether anything was changed. `around` is only checked.
fn lock(
    key: &[u8],
    start: &[u8],
    around: &[u8],
    data: &[u8],
    tag_length: usize,
) -> Result<Vec<u8>, Problem> {
    let mut data = data.to_vec();
    if let Ok(start) = Nonce::try_assume_unique_for_key(start) {
        let around = Aad::from(around);
        let tag = gcm(key)?.seal_in_place_separate_tag(start, around, &mut data);
        let tag = tag.map_err(|_| FAILED)?;
        data.extend(&tag.as_ref()[..tag_length.min(AES_BLOCK)]);
        return Ok(data);
    }
    let lock = Lock::new(key, start)?;
    lock.crypt(&mut data)?;
    let tag = lock.tag(around, &data)?;
    data.extend(&tag[..tag_length.min(AES_BLOCK)]);
    Ok(data)
}

fn unlock(
    key: &[u8],
    start: &[u8],
    around: &[u8],
    data: &[u8],
    tag_length: usize,
) -> Result<Vec<u8>, Problem> {
    let mut data = data.to_vec();
    if tag_length == AES_BLOCK
        && let Ok(start) = Nonce::try_assume_unique_for_key(start)
    {
        let opened = gcm(key)?.open_in_place(start, Aad::from(around), &mut data);
        let length = opened.map_err(|_| FAILED)?.len();
        data.truncate(length);
        return Ok(data);
    }
    let end = data.len().checked_sub(tag_length).ok_or(FAILED)?;
    let tag = data.split_off(end);
    let lock = Lock::new(key, start)?;
    let wanted = lock.tag(around, &data)?;
    verify_slices_are_equal(&wanted[..tag_length.min(AES_BLOCK)], &tag).map_err(|_| FAILED)?;
    lock.crypt(&mut data)?;
    Ok(data)
}

/// The same for all that the library does not do: starts that do not have 12 bytes, and short tags.
struct Lock<'a> {
    key: &'a [u8],
    factor: u128,
    start: u128,
}

impl<'a> Lock<'a> {
    fn new(key: &'a [u8], start: &[u8]) -> Result<Self, Problem> {
        if start.is_empty() {
            return Err(Operation("What it starts with cannot be empty"));
        }
        let factor = u128::from_be_bytes(encrypt_block(key, [0; AES_BLOCK])?);
        let start = if start.len() == aead::NONCE_LEN {
            let bytes = start
                .iter()
                .fold(0, |sum, byte| sum << 8 | u128::from(*byte));
            bytes << 32 | 1
        } else {
            sum_up(factor, &[], start)
        };
        Ok(Self { key, factor, start })
    }

    fn crypt(&self, data: &mut [u8]) -> Result<(), Problem> {
        let after = (self.start as u32).wrapping_add(1);
        let first = self.start >> 32 << 32 | u128::from(after);
        count(self.key, first.to_be_bytes(), 32, data)
    }

    fn tag(&self, around: &[u8], data: &[u8]) -> Result<Block, Problem> {
        let mask = u128::from_be_bytes(encrypt_block(self.key, self.start.to_be_bytes())?);
        Ok((sum_up(self.factor, around, data) ^ mask).to_be_bytes())
    }
}

/// The sum that shows whether data was changed (GHASH).
fn sum_up(factor: u128, around: &[u8], data: &[u8]) -> u128 {
    let mut sum = 0;
    for chunk in around.chunks(AES_BLOCK).chain(data.chunks(AES_BLOCK)) {
        let mut block = [0; AES_BLOCK];
        block[..chunk.len()].copy_from_slice(chunk);
        sum = multiply(sum ^ u128::from_be_bytes(block), factor);
    }
    let sizes = (around.len() as u128 * 8) << 64 | (data.len() as u128 * 8);
    multiply(sum ^ sizes, factor)
}

/// Multiplies numbers of a field where the highest bit is the smallest one.
fn multiply(one: u128, other: u128) -> u128 {
    let (mut product, mut shifted) = (0, other);
    for bit in (0..128).rev() {
        product ^= shifted * (one >> bit & 1);
        shifted = (shifted >> 1) ^ ((0xe1 << 120) * (shifted & 1));
    }
    product
}

fn encrypt_block(key: &[u8], mut block: Block) -> Result<Block, Problem> {
    let key = EncryptingKey::ecb(aes(key)?).map_err(|_| FAILED)?;
    key.encrypt(&mut block).map_err(|_| FAILED)?;
    Ok(block)
}

/// What wrapped keys start with, to show that nothing was changed (RFC 3394).
const WRAP_START: u64 = 0xa6a6_a6a6_a6a6_a6a6;
const HALF: usize = AES_BLOCK / 2;

/// AES-KW, which is made for other keys.
fn wrap(key: &[u8], data: &[u8]) -> Result<Vec<u8>, Problem> {
    if data.len() < AES_BLOCK || !data.len().is_multiple_of(HALF) {
        return Err(Operation("Only 16, 24, 32 and so on bytes can be wrapped"));
    }
    let key = EncryptingKey::ecb(aes(key)?).map_err(|_| FAILED)?;
    let (mut start, mut data) = (WRAP_START, data.to_vec());
    let halves = data.len() / HALF;
    for step in 0..6 * halves {
        let half = &mut data[step % halves * HALF..][..HALF];
        let mut block = [0; AES_BLOCK];
        block[..HALF].copy_from_slice(&start.to_be_bytes());
        block[HALF..].copy_from_slice(half);
        key.encrypt(&mut block).map_err(|_| FAILED)?;
        start = first_half(&block) ^ (step as u64 + 1);
        half.copy_from_slice(&block[HALF..]);
    }
    Ok([&start.to_be_bytes()[..], &data].concat())
}

fn unwrap(key: &[u8], data: &[u8]) -> Result<Vec<u8>, Problem> {
    if data.len() < AES_BLOCK + HALF || !data.len().is_multiple_of(HALF) {
        return Err(FAILED);
    }
    let key = DecryptingKey::ecb(aes(key)?).map_err(|_| FAILED)?;
    let (mut start, mut data) = (first_half(data), data[HALF..].to_vec());
    let halves = data.len() / HALF;
    for step in (0..6 * halves).rev() {
        let half = &mut data[step % halves * HALF..][..HALF];
        let mut block = [0; AES_BLOCK];
        block[..HALF].copy_from_slice(&(start ^ (step as u64 + 1)).to_be_bytes());
        block[HALF..].copy_from_slice(half);
        let done = key.decrypt(&mut block, DecryptionContext::None);
        done.map_err(|_| FAILED)?;
        start = first_half(&block);
        half.copy_from_slice(&block[HALF..]);
    }
    let is_good = verify_slices_are_equal(&start.to_be_bytes(), &WRAP_START.to_be_bytes());
    is_good.map_err(|_| FAILED)?;
    Ok(data)
}

fn first_half(block: &[u8]) -> u64 {
    let half = block.first_chunk().copied().unwrap_or_default();
    u64::from_be_bytes(half)
}

// === New secrets from old ones ===

fn derive_from_password(
    hash: &str,
    password: &[u8],
    salt: &[u8],
    rounds: u32,
    length: u32,
) -> Result<Vec<u8>, Problem> {
    /// Nobody needs more bytes than this.
    const MOST: u32 = 1 << 20;
    let algorithm = match hash {
        "SHA-1" => pbkdf2::PBKDF2_HMAC_SHA1,
        "SHA-256" => pbkdf2::PBKDF2_HMAC_SHA256,
        "SHA-384" => pbkdf2::PBKDF2_HMAC_SHA384,
        "SHA-512" => pbkdf2::PBKDF2_HMAC_SHA512,
        _ => return Err(NotSupported("This hash is not supported")),
    };
    let rounds = NonZeroU32::new(rounds).ok_or(Operation("There has to be at least one round"))?;
    if length > MOST {
        return Err(Operation("This is too long"));
    }
    let mut out = vec![0; length as usize];
    if !out.is_empty() {
        pbkdf2::derive(algorithm, rounds, salt, password, &mut out);
    }
    Ok(out)
}

fn derive(
    hash: &str,
    secret: &[u8],
    salt: &[u8],
    purpose: &[u8],
    length: usize,
) -> Result<Vec<u8>, Problem> {
    struct Length(usize);
    impl hkdf::KeyType for Length {
        fn len(&self) -> usize {
            self.0
        }
    }
    let algorithm = match hash {
        "SHA-1" => hkdf::HKDF_SHA1_FOR_LEGACY_USE_ONLY,
        "SHA-256" => hkdf::HKDF_SHA256,
        "SHA-384" => hkdf::HKDF_SHA384,
        "SHA-512" => hkdf::HKDF_SHA512,
        _ => return Err(NotSupported("This hash is not supported")),
    };
    let mut out = vec![0; length.min(1 << 16)];
    let key = hkdf::Salt::new(algorithm, salt).extract(secret);
    key.expand(&[purpose], Length(length))
        .and_then(|result| result.fill(&mut out))
        .map_err(|_| Operation("This is too long"))?;
    Ok(out)
}

// === Curves ===

fn curve(kind: &str) -> Result<&'static agreement::Algorithm, Problem> {
    Ok(match kind {
        "P-256" => &agreement::ECDH_P256,
        "P-384" => &agreement::ECDH_P384,
        "P-521" => &agreement::ECDH_P521,
        "X25519" => &agreement::X25519,
        _ => return Err(NotSupported("This curve is not supported")),
    })
}

fn private_key(kind: &str, secret: &[u8]) -> Result<PrivateKey, Problem> {
    PrivateKey::from_private_key(curve(kind)?, secret).map_err(|_| WRONG_KEY)
}

/// The point that belongs to a secret number.
fn point_of(kind: &str, secret: &[u8]) -> Result<Vec<u8>, Problem> {
    if kind == "Ed25519" {
        let pair = ed25519_pair(secret)?;
        return Ok(pair.public_key().as_ref().to_vec());
    }
    let point = private_key(kind, secret)?.compute_public_key();
    Ok(point.map_err(|_| WRONG_KEY)?.as_ref().to_vec())
}

fn ed25519_pair(secret: &[u8]) -> Result<Ed25519KeyPair, Problem> {
    if secret.len() != 32 {
        return Err(WRONG_KEY);
    }
    Ed25519KeyPair::from_seed_unchecked(secret).map_err(|_| WRONG_KEY)
}

fn generate(kind: &str) -> Answer {
    let secret = if let "X25519" | "Ed25519" = kind {
        // Any number is good.
        let mut secret = vec![0; 32];
        rand::fill(&mut secret).map_err(|_| FAILED)?;
        secret
    } else {
        let key = PrivateKey::generate(curve(kind)?).map_err(|_| FAILED)?;
        let secret: EcPrivateKeyBin = key.as_be_bytes().map_err(|_| FAILED)?;
        secret.as_ref().to_vec()
    };
    let point = point_of(kind, &secret)?;
    Ok(vec![secret, point])
}

/// Fits a hash to a curve, which only takes one of its own size: too long ones are cut off, and short ones
/// are the same number with zeros in front.
fn fitting(hash: &[u8], size: &'static digest::Algorithm) -> Result<Digest, Problem> {
    let mut bytes = vec![0; size.output_len().saturating_sub(hash.len())];
    bytes.extend(&hash[..hash.len().min(size.output_len())]);
    Digest::import_less_safe(&bytes, size).map_err(|_| FAILED)
}

/// Signs with a key on a curve. All except for Ed25519 take a hash instead of the data.
fn sign(kind: &str, secret: &[u8], point: &[u8], data: &[u8]) -> Result<Vec<u8>, Problem> {
    let (algorithm, size) = match kind {
        "P-256" => (&ECDSA_P256_SHA256_FIXED_SIGNING, &digest::SHA256),
        "P-384" => (&ECDSA_P384_SHA384_FIXED_SIGNING, &digest::SHA384),
        "P-521" => (&ECDSA_P521_SHA512_FIXED_SIGNING, &digest::SHA512),
        "Ed25519" => {
            let signature = ed25519_pair(secret)?.try_sign(data);
            return Ok(signature.map_err(|_| FAILED)?.as_ref().to_vec());
        }
        _ => return Err(NotSupported("This curve is not supported")),
    };
    let pair = EcdsaKeyPair::from_private_key_and_public_key(algorithm, secret, point);
    let signature = pair
        .map_err(|_| WRONG_KEY)?
        .sign_digest(&fitting(data, size)?);
    Ok(signature.map_err(|_| FAILED)?.as_ref().to_vec())
}

fn check(kind: &str, point: &[u8], signature: &[u8], data: &[u8]) -> Answer {
    let (algorithm, size) = match kind {
        "P-256" => (&ECDSA_P256_SHA256_FIXED, &digest::SHA256),
        "P-384" => (&ECDSA_P384_SHA384_FIXED, &digest::SHA384),
        "P-521" => (&ECDSA_P521_SHA512_FIXED, &digest::SHA512),
        "Ed25519" => {
            let key = UnparsedPublicKey::new(&signature::ED25519, point);
            return Ok(yes(key.verify(data, signature).is_ok()));
        }
        _ => return Err(NotSupported("This curve is not supported")),
    };
    let key = UnparsedPublicKey::new(algorithm, point);
    let result = key.verify_digest(&fitting(data, size)?, signature);
    Ok(yes(result.is_ok()))
}

// === RSA ===

/// Only the newer kind of signatures (PSS) has a salt.
fn padding(salt: Option<&u32>) -> (RsaSignaturePadding, RsaPssSaltLength) {
    match salt {
        None => (RsaSignaturePadding::PKCS1, RsaPssSaltLength::Digest),
        // No key has room for more than this.
        Some(salt) => {
            let salt = u16::try_from(*salt).unwrap_or(u16::MAX);
            (RsaSignaturePadding::PSS, RsaPssSaltLength::Custom(salt))
        }
    }
}

fn bits_of(number: &[u8]) -> usize {
    let number = formats::without_zeros(number);
    let first = number.first().map_or(0, |first| first.leading_zeros());
    number.len() * 8 - first as usize
}

fn rsa_pair(key: &[&[u8]]) -> Result<RsaKeyPair, Problem> {
    let [n, e, d, p, q, dp, dq, qi] = *key else {
        return Err(WRONG_KEY);
    };
    if bits_of(n) < 2048 {
        return Err(TOO_SMALL);
    }
    let (public_key, d_p, d_q) = (PublicKeyComponents { n, e }, dp, dq);
    RsaKeyPair::from_components(&KeyPairComponents {
        public_key,
        d,
        p,
        q,
        dP: d_p,
        dQ: d_q,
        qInv: qi,
    })
    .map_err(|_| WRONG_KEY)
}

fn sign_rsa(
    name: &str,
    salt: Option<&u32>,
    pair: &RsaKeyPair,
    data: &[u8],
) -> Result<Vec<u8>, Problem> {
    let (padding, salt) = padding(salt);
    let encoding = RsaSignatureEncoding::get(padding, hash(name)?);
    let encoding = encoding.ok_or(NotSupported("RSA signatures with SHA-1 are not supported"))?;
    let encoding = encoding.copy_with_pss_salt_length(salt);
    let mut signature = vec![0; pair.public_modulus_len()];
    pair.sign(&encoding, &SystemRandom::new(), data, &mut signature)
        .map_err(|_| FAILED)?;
    Ok(signature)
}

fn check_rsa(
    name: &str,
    salt: Option<&u32>,
    key: PublicKeyComponents<&&[u8]>,
    signature: &[u8],
    data: &[u8],
) -> Answer {
    let (padding, salt) = padding(salt);
    let is_old = padding == RsaSignaturePadding::PKCS1;
    // Old signatures can still be checked.
    let parameters = match name {
        "SHA-1" if is_old => Some(&signature::RSA_PKCS1_1024_8192_SHA1_FOR_LEGACY_USE_ONLY),
        "SHA-256" if is_old => Some(&signature::RSA_PKCS1_1024_8192_SHA256_FOR_LEGACY_USE_ONLY),
        "SHA-512" if is_old => Some(&signature::RSA_PKCS1_1024_8192_SHA512_FOR_LEGACY_USE_ONLY),
        _ if bits_of(key.n) < 2048 => return Err(TOO_SMALL),
        _ => RsaParameters::get(padding, hash(name)?, KeySize::Rsa2048),
    };
    let parameters =
        parameters.ok_or(NotSupported("RSA signatures with SHA-1 are not supported"))?;
    let parameters = parameters.copy_with_pss_salt_length(salt);
    Ok(yes(key.verify(&parameters, data, signature).is_ok()))
}

fn oaep(hash: &str) -> Result<&'static OaepAlgorithm, Problem> {
    Ok(match hash {
        "SHA-1" => &OAEP_SHA1_MGF1SHA1,
        "SHA-256" => &OAEP_SHA256_MGF1SHA256,
        "SHA-384" => &OAEP_SHA384_MGF1SHA384,
        "SHA-512" => &OAEP_SHA512_MGF1SHA512,
        _ => return Err(NotSupported("This hash is not supported")),
    })
}

fn encrypt(hash: &str, label: &[u8], key: &[&[u8]], data: &[u8]) -> Result<Vec<u8>, Problem> {
    let [n, _] = key else { return Err(WRONG_KEY) };
    if bits_of(n) < 2048 {
        return Err(TOO_SMALL);
    }
    let der = formats::write_public("RSA", key).ok_or(WRONG_KEY)?;
    let key = PublicEncryptingKey::from_der(&der).map_err(|_| WRONG_KEY)?;
    let key = OaepPublicEncryptingKey::new(key).map_err(|_| WRONG_KEY)?;
    let mut out = vec![0; key.ciphertext_size()];
    let label = (!label.is_empty()).then_some(label);
    let done = key.encrypt(oaep(hash)?, data, &mut out, label);
    let length = done.map_err(|_| FAILED)?.len();
    out.truncate(length);
    Ok(out)
}

fn decrypt(hash: &str, label: &[u8], key: &[&[u8]], data: &[u8]) -> Result<Vec<u8>, Problem> {
    let der = formats::write_private("RSA", key).ok_or(WRONG_KEY)?;
    let key = PrivateDecryptingKey::from_pkcs8(&der).map_err(|_| WRONG_KEY)?;
    let key = OaepPrivateDecryptingKey::new(key).map_err(|_| WRONG_KEY)?;
    let mut out = vec![0; key.min_output_size()];
    let label = (!label.is_empty()).then_some(label);
    let done = key.decrypt(oaep(hash)?, data, &mut out, label);
    let length = done.map_err(|_| FAILED)?.len();
    out.truncate(length);
    Ok(out)
}

// === Keys from elsewhere ===

/// Checks a public key, and gives its parts the way that everything else here wants them.
fn public_key(kind: &str, parts: &[&[u8]]) -> Answer {
    match (kind, parts) {
        ("RSA", [n, e]) => {
            let (n, e) = (formats::without_zeros(n), formats::without_zeros(e));
            if bits_of(n) < 1024 {
                return Err(NotSupported(
                    "RSA keys with less than 1024 bits are not supported",
                ));
            }
            let der = formats::write_public(kind, &[n, e]).ok_or(WRONG_KEY)?;
            PublicEncryptingKey::from_der(&der)
                .map(drop)
                .or_else(|error| {
                    // This says no to small keys, which are still good for checking signatures.
                    let is_small = (1024..2048).contains(&bits_of(n));
                    let is_good =
                        is_small && signature::RsaSubjectPublicKey::from_der(&der).is_ok();
                    if is_good { Ok(()) } else { Err(error) }
                })
                .map_err(|_| WRONG_KEY)?;
            Ok(vec![n.to_vec(), e.to_vec()])
        }
        ("Ed25519", [point]) if point.len() == 32 => Ok(vec![point.to_vec()]),
        ("P-256" | "P-384" | "P-521" | "X25519", [point]) => {
            // Points can also be shortened, but nobody uses that here.
            let is_whole = kind == "X25519" || point.first() == Some(&4);
            let key = agreement::UnparsedPublicKey::new(curve(kind)?, point);
            let is_good = is_whole && agreement::ParsedPublicKey::try_from(key).is_ok();
            is_good.then(|| vec![point.to_vec()]).ok_or(WRONG_KEY)
        }
        _ => Err(WRONG_KEY),
    }
}

/// The same for a private key, with the point if that is missing.
fn whole_private_key(kind: &str, parts: &[&[u8]]) -> Answer {
    if kind == "RSA" {
        let parts: Vec<_> = parts
            .iter()
            .map(|part| formats::without_zeros(part))
            .collect();
        rsa_pair(&parts)?;
        return Ok(parts.into_iter().map(<[u8]>::to_vec).collect());
    }
    let [secret, rest @ ..] = parts else {
        return Err(WRONG_KEY);
    };
    let point = point_of(kind, secret)?;
    if rest.iter().any(|known| *known != point) {
        return Err(Data("The parts of this key do not belong together"));
    }
    Ok(vec![secret.to_vec(), point])
}
