//! Tests of packing and unpacking data.

use std::io;

use super::super::packing::Packing;
use super::*;

const FORMATS: [&str; 4] = ["deflate", "deflate-raw", "gzip", "brotli"];

/// What a script does with an answer that has "cat " six times, packed by another program.
const CATS: &str = "const cats = {
    gzip: 'H4sIAAAAAAAAA0tOLFFIxoIBr2Y+ZRgAAAA=',
    deflate: 'eJxLTixRSMaCAWcCCBE=',
    'deflate-raw': 'S04sUUjGggE=',
    brotli: 'GxcA+KVBwsboxBgBgDk=',
};
const bytes = (text) => Uint8Array.from(atob(text), (c) => c.charCodeAt());
const through = (data, stream) => new Response(new Blob([data]).stream().pipeThrough(stream)).text();";

/// Puts data through all at once, and gives what came out and how much there was at most in one go.
fn put_through(mut packing: Packing, input: &[u8]) -> io::Result<(Vec<u8>, usize)> {
    let (mut output, mut at, mut most) = (Vec::new(), 0, 0);
    loop {
        let (done, mut piece) = packing.step(&input[at..])?;
        at += done;
        most = most.max(piece.len());
        if at == input.len() && piece.is_empty() {
            output.append(&mut packing.finish()?);
            return Ok((output, most));
        }
        output.append(&mut piece);
    }
}

fn pack(format: &str, input: &[u8]) -> Vec<u8> {
    let packing = Packing::new(format, true).unwrap();
    put_through(packing, input).unwrap().0
}

fn unpack(format: &str, input: &[u8]) -> io::Result<(Vec<u8>, usize)> {
    put_through(Packing::new(format, false).unwrap(), input)
}

#[test]
fn little_data_that_becomes_much_comes_in_pieces() {
    let much = vec![b'a'; 4 << 20];
    for format in FORMATS {
        let packed = pack(format, &much);
        assert!(packed.len() < 10_000, "{format}: {}", packed.len());
        let (unpacked, most) = unpack(format, &packed).unwrap();
        assert!(unpacked == much, "{format}");
        assert!(most < 300_000, "{format}: {most}");
    }
}

#[test]
fn damaged_data_is_an_error() {
    let text: Vec<u8> = (0..600_u32)
        .flat_map(|n| (n * n % 977).to_string().into_bytes())
        .collect();
    for format in FORMATS {
        let packed = pack(format, &text);
        assert_eq!(unpack(format, &packed).unwrap().0, text);
        for end in 0..packed.len() {
            assert!(unpack(format, &packed[..end]).is_err(), "{format}: {end}");
        }
        assert!(unpack(format, &[&packed[..], b"x"].concat()).is_err());
        // Without a checksum, this can give something wrong, but it should always end.
        for at in 0..packed.len() {
            let mut wrong = packed.clone();
            wrong[at] ^= 1 << (at % 8);
            let _ = unpack(format, &wrong);
        }
    }
    assert!(Packing::new("zip", true).is_none());
}

#[test]
fn scripts_can_pack_and_unpack() {
    let html = format!(
        "<script>{CATS} (async () => {{
            for (const [format, data] of Object.entries(cats)) {{
                console.log(await through(bytes(data), new DecompressionStream(format)));
                const packed = new Blob(['ä'.repeat(500)]).stream().pipeThrough(new CompressionStream(format));
                console.log((await through(await new Response(packed).blob(), new DecompressionStream(format))).length);
            }}
            const stream = new DecompressionStream('gzip'), writer = stream.writable.getWriter(), reader = stream.readable.getReader();
            for (const byte of bytes(cats.gzip)) writer.write(Uint8Array.of(byte));
            writer.close();
            let text = ''; for (let part; !(part = await reader.read()).done;) text += new TextDecoder().decode(part.value);
            console.log(text, String(stream), stream.readable === stream.readable, stream instanceof TransformStream);
            for (const format of ['zip', undefined]) try {{ new CompressionStream(format); }} catch (e) {{ console.log(e.name); }}
        }})();</script>"
    );
    let cats = "cat cat cat cat cat cat ";
    let mut expected = [cats, "500"].repeat(4);
    let whole = format!("{cats} [object DecompressionStream] true false");
    expected.extend([whole.as_str(), "TypeError", "TypeError"]);
    assert_eq!(logged(&html), expected);
}

#[test]
fn readers_hear_of_problems_in_transforms() {
    let html = format!(
        "<script>{CATS} (async () => {{
            const failure = (work) => work.then(() => 'fine', (e) => e.name);
            for (const data of [bytes(cats.gzip).slice(0, 20), 'no gzip', '']) console.log(await failure(through(data, new DecompressionStream('gzip'))));
            const {{ readable, writable }} = new CompressionStream('gzip'), writer = writable.getWriter();
            console.log((await Promise.all([failure(writer.write('text')), failure(readable.getReader().read()), failure(writer.closed)])).join());
            const wrong = () => {{ throw new RangeError('no'); }};
            console.log(await failure(through('a', new TransformStream({{ transform: wrong }}))), await failure(through('a', new TransformStream({{ flush: wrong }}))));
            let count = 0;
            const ended = new TransformStream({{ cancel() {{ count++; ended.readable.cancel(); }} }});
            await ended.writable.abort();
            console.log(count);
        }})();</script>"
    );
    assert_eq!(
        logged(&html),
        [
            "TypeError",
            "TypeError",
            "TypeError",
            "TypeError,TypeError,TypeError",
            "RangeError RangeError",
            "1",
        ]
    );
}
