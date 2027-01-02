//! Makes small PDFs, for this and other tests.

use super::*;

/// A page with what is on it, in the language of PDFs, and with more that its object says.
pub struct Made {
    pub content: String,
    pub more: String,
}

impl Made {
    pub fn new(content: impl Into<String>) -> Self {
        Self {
            content: content.into(),
            more: String::new(),
        }
    }

    pub fn with(self, more: &str) -> Self {
        let more = self.more + more;
        Self { more, ..self }
    }
}

/// Writes a text. The places are in points, from the bottom left.
pub fn write(x: f64, y: f64, size: f64, text: &str) -> String {
    format!("BT /F1 {size} Tf {x} {y} Td ({text}) Tj ET\n")
}

/// Writes lines below each other, with their usual distance.
pub fn write_lines(x: f64, y: f64, size: f64, lines: &[&str]) -> String {
    let lines = lines.iter().enumerate();
    lines
        .map(|(index, text)| write(x, y - 1.2 * size * index as f64, size, text))
        .collect()
}

/// A file with these pages. `more` has further objects, from number 10 on. The pages have the odd numbers from 101 on.
pub fn made(pages: &[Made], more: &[&str]) -> Vec<u8> {
    made_with("", pages, more)
}

/// The same with something more in the object that leads to everything else.
pub fn made_with(root: &str, pages: &[Made], more: &[&str]) -> Vec<u8> {
    let numbers = (0..pages.len()).map(|index| 101 + 2 * index);
    let kids: String = numbers
        .clone()
        .map(|number| format!("{number} 0 R "))
        .collect();
    let mut objects = vec![
        (1, format!("<< /Type /Catalog /Pages 2 0 R {root} >>")),
        (
            2,
            format!("<< /Type /Pages /Count {} /Kids [{kids}] >>", pages.len()),
        ),
        (
            3,
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>"
                .to_owned(),
        ),
    ];
    for (number, object) in (10..).zip(more) {
        objects.push((number, (*object).to_owned()));
    }
    for (number, page) in numbers.zip(pages) {
        let Made { content, more } = page;
        let size = match more.contains("/MediaBox") {
            true => "",
            false => "/MediaBox [0 0 600 800]",
        };
        let content_number = number + 1;
        objects.push((
            number,
            format!(
                "<< /Type /Page /Parent 2 0 R {size} /Contents {content_number} 0 R \
                 /Resources << /Font << /F1 3 0 R >> /XObject << /X 10 0 R >> >> {more} >>"
            ),
        ));
        let length = content.len();
        objects.push((
            content_number,
            format!("<< /Length {length} >>\nstream\n{content}\nendstream"),
        ));
    }
    let mut file = "%PDF-1.7\n".to_owned();
    let mut table = String::new();
    for (number, object) in objects {
        table += &format!("{number} 1\n{:010} 00000 n \n", file.len());
        file += &format!("{number} 0 obj\n{object}\nendobj\n");
    }
    let start = file.len();
    file += &format!(
        "xref\n0 1\n0000000000 65535 f \n{table}trailer\n<< /Root 1 0 R /Size 10000 >>\nstartxref\n{start}\n%%EOF\n"
    );
    file.into_bytes()
}

/// Forms that use each other again and again, so that nobody can draw all of them.
pub fn endless() -> Vec<u8> {
    let form = |next: usize| {
        let content = "/X Do ".repeat(20);
        format!(
            "<< /Type /XObject /Subtype /Form /BBox [0 0 600 800] /Length {} \
             /Resources << /XObject << /X {next} 0 R >> >> >>\nstream\n{content}\nendstream",
            content.len()
        )
    };
    let mut forms: Vec<String> = (11..22).map(form).collect();
    let last = "0 0 m 600 800 l S";
    forms.push(format!(
        "<< /Type /XObject /Subtype /Form /BBox [0 0 600 800] /Length {} >>\nstream\n{last}\nendstream",
        last.len()
    ));
    let forms: Vec<&str> = forms.iter().map(String::as_str).collect();
    made(&[Made::new("/X Do")], &forms)
}

#[test]
fn titles_can_have_any_letters() {
    assert_eq!(read_text(b"Plain"), "Plain");
    assert_eq!(read_text(b"\xFE\xFF\x1E\xBF\x00n"), "ến");
    assert_eq!(read_text("\u{FEFF}Việt".as_bytes()), "Việt");
    assert_eq!(read_text(b"caf\xE9"), "café");
}

#[test]
fn only_light_pixels_become_dark() {
    let (white, black, red) = ([255; 4], [0, 0, 0, 255], [200, 30, 30, 255]);
    let mut pixels = [white, black, red, white].concat();
    turn(&mut pixels, 4, &[Rect::new(3.0, 0.0, 4.0, 1.0)]);
    let pixels = pixels.as_chunks::<4>().0;
    assert!(pixels[0][0] < 50 && pixels[1][0] > 200);
    assert!(pixels[2][0] > pixels[2][1] + 60);
    assert_eq!(pixels[3], white);
}
