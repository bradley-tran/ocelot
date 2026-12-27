//! The formats that keys are written in: `spki` for public ones, and `pkcs8` for private ones. Both are
//! lists of DER that say what kind of key it is.

/// The parts of a key, without zeros in front of numbers. The first ones are for everybody:
/// - `RSA`: `n` and `e`, and if it is private, also `d`, `p`, `q`, `dp`, `dq` and `qi`
/// - all others: the point, and if it is private, the secret number before it
pub type Parts = Vec<Vec<u8>>;

const INTEGER: u8 = 0x02;
const BITS: u8 = 0x03;
const BYTES: u8 = 0x04;
const NAME: u8 = 0x06;
const LIST: u8 = 0x30;
/// Whatever comes first or second and does not have to be there.
const FIRST: u8 = 0xa0;
const SECOND: u8 = 0xa1;

const RSA: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 1, 1, 1];
const CURVE: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 2, 1];
const NOTHING: &[u8] = &[5, 0];

/// The name of a kind of key in DER. All those on a curve that has no name of its own share another one.
fn name_of(kind: &str) -> Option<&'static [u8]> {
    Some(match kind {
        "P-256" => &[0x2a, 0x86, 0x48, 0xce, 0x3d, 3, 1, 7],
        "P-384" => &[0x2b, 0x81, 4, 0, 0x22],
        "P-521" => &[0x2b, 0x81, 4, 0, 0x23],
        "X25519" => &[0x2b, 0x65, 0x6e],
        "Ed25519" => &[0x2b, 0x65, 0x70],
        "RSA" => RSA,
        _ => return None,
    })
}

fn write(tag: u8, parts: &[&[u8]]) -> Vec<u8> {
    let length: usize = parts.iter().map(|part| part.len()).sum();
    let mut out = vec![tag];
    if length < 0x80 {
        out.push(length as u8);
    } else {
        let bytes = length.to_be_bytes();
        let bytes = without_zeros(&bytes);
        out.push(0x80 | bytes.len() as u8);
        out.extend(bytes);
    }
    parts.iter().for_each(|part| out.extend(*part));
    out
}

/// A number that is never negative.
fn write_number(number: &[u8]) -> Vec<u8> {
    let number = without_zeros(number);
    let needs_zero = number.first().is_none_or(|first| first & 0x80 != 0);
    write(INTEGER, &[if needs_zero { &[0] } else { &[] }, number])
}

pub fn without_zeros(number: &[u8]) -> &[u8] {
    let zeros = number.iter().take_while(|byte| **byte == 0).count();
    &number[zeros..]
}

/// Says what kind of key follows.
fn write_kind(kind: &str) -> Option<Vec<u8>> {
    let name = write(NAME, &[name_of(kind)?]);
    Some(match kind {
        "RSA" => write(LIST, &[&name, NOTHING]),
        "X25519" | "Ed25519" => write(LIST, &[&name]),
        _ => write(LIST, &[&write(NAME, &[CURVE]), &name]),
    })
}

/// Takes a part with this tag from the front, and gives its content.
fn read<'a>(der: &mut &'a [u8], tag: u8) -> Option<&'a [u8]> {
    let (&[found, length], mut rest) = der.split_first_chunk()?;
    if found != tag {
        return None;
    }
    let length = match length {
        0..=0x7f => length.into(),
        0x81..=0x84 => {
            let (bytes, after) = rest.split_at_checked((length - 0x80).into())?;
            rest = after;
            bytes
                .iter()
                .fold(0, |sum, byte| sum << 8 | usize::from(*byte))
        }
        _ => return None,
    };
    let (content, rest) = rest.split_at_checked(length)?;
    *der = rest;
    Some(content)
}

fn read_number<'a>(der: &mut &'a [u8]) -> Option<&'a [u8]> {
    let number = read(der, INTEGER)?;
    let is_negative = number.first()? & 0x80 != 0;
    (!is_negative).then(|| without_zeros(number))
}

/// Reads as many numbers as there have to be, and nothing else.
fn read_numbers(der: &[u8], count: usize) -> Option<Parts> {
    let mut rest = der;
    let numbers = (0..count).map(|_| read_number(&mut rest).map(<[u8]>::to_vec));
    let numbers = numbers.collect::<Option<Vec<_>>>()?;
    rest.is_empty().then_some(numbers)
}

fn read_bits<'a>(der: &mut &'a [u8]) -> Option<&'a [u8]> {
    // The first byte says how many bits at the end do not count.
    read(der, BITS)?.strip_prefix(&[0])
}

/// Whether what follows is about this kind of key.
fn read_kind(der: &mut &[u8], kind: &str) -> Option<()> {
    let found = read(der, LIST)?;
    let wanted = write_kind(kind)?;
    let wanted = read(&mut wanted.as_slice(), LIST)?;
    // Some leave out that there is nothing more to say about RSA.
    let is_good = found == wanted || Some(found) == wanted.strip_suffix(NOTHING);
    is_good.then_some(())
}

pub fn write_public(kind: &str, parts: &[&[u8]]) -> Option<Vec<u8>> {
    let key = match (kind, parts) {
        ("RSA", [n, e, ..]) => write(LIST, &[&write_number(n), &write_number(e)]),
        ("RSA", _) => return None,
        (_, [point]) => point.to_vec(),
        _ => return None,
    };
    let kind = write_kind(kind)?;
    Some(write(LIST, &[&kind, &write(BITS, &[&[0], &key])]))
}

/// Gives the parts of a key. Whether they are any good is another question.
pub fn read_public(kind: &str, der: &[u8]) -> Option<Parts> {
    let mut rest = der;
    let mut list = read(&mut rest, LIST)?;
    read_kind(&mut list, kind)?;
    let mut key = read_bits(&mut list)?;
    if !rest.is_empty() || !list.is_empty() {
        return None;
    }
    if kind != "RSA" {
        return Some(vec![key.to_vec()]);
    }
    let numbers = read_numbers(read(&mut key, LIST)?, 2)?;
    key.is_empty().then_some(numbers)
}

pub fn write_private(kind: &str, parts: &[&[u8]]) -> Option<Vec<u8>> {
    let key = match (kind, parts) {
        ("RSA", numbers) if numbers.len() == 8 => {
            let numbers: Vec<_> = numbers.iter().map(|number| write_number(number)).collect();
            let mut list: Vec<&[u8]> = vec![&[INTEGER, 1, 0]];
            list.extend(numbers.iter().map(Vec::as_slice));
            write(LIST, &list)
        }
        ("RSA", _) => return None,
        ("X25519" | "Ed25519", [secret, _]) => write(BYTES, &[secret]),
        (_, [secret, point]) => {
            let point = write(SECOND, &[&write(BITS, &[&[0], point])]);
            write(LIST, &[&[INTEGER, 1, 1], &write(BYTES, &[secret]), &point])
        }
        _ => return None,
    };
    let kind = write_kind(kind)?;
    Some(write(
        LIST,
        &[&[INTEGER, 1, 0], &kind, &write(BYTES, &[&key])],
    ))
}

/// Gives the parts of a key, which may lack its point.
pub fn read_private(kind: &str, der: &[u8]) -> Option<Parts> {
    let mut rest = der;
    let mut list = read(&mut rest, LIST)?;
    let version = read_number(&mut list)?;
    read_kind(&mut list, kind)?;
    // More about the key can follow, but nobody needs that.
    let mut key = read(&mut list, BYTES)?;
    if !rest.is_empty() || !matches!(version, [] | [1]) {
        return None;
    }
    if matches!(kind, "X25519" | "Ed25519") {
        let secret = read(&mut key, BYTES)?;
        return key.is_empty().then(|| vec![secret.to_vec()]);
    }
    let mut list = read(&mut key, LIST)?;
    let version = read_number(&mut list)?;
    if !key.is_empty() || version != if kind == "RSA" { &[][..] } else { &[1] } {
        return None;
    }
    if kind == "RSA" {
        return read_numbers(list, 8);
    }
    let mut parts = vec![read(&mut list, BYTES)?.to_vec()];
    if let Some(mut curve) = read(&mut list, FIRST)
        && read(&mut curve, NAME) != name_of(kind)
    {
        return None;
    }
    if let Some(mut point) = read(&mut list, SECOND) {
        parts.push(read_bits(&mut point)?.to_vec());
    }
    list.is_empty().then_some(parts)
}
