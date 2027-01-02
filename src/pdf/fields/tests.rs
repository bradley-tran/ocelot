//! Fills in forms, and reads the files again that come out of it.

use hayro::hayro_syntax::Pdf;

use super::super::read_form;
use super::super::tests::{Made, made_with};
use super::*;
use crate::typefaces;

/// A form with these fields on its only page. They are the objects from number 11 on.
fn form_with(more: &str, fields: &[&str]) -> Vec<u8> {
    let numbers = (11..).take(fields.len());
    let all: String = numbers.map(|number| format!("{number} 0 R ")).collect();
    let root = format!(
        "/AcroForm << /Fields [{all}] /DA (/Helv 0 Tf 0 g) /DR << /Font << /Helv 3 0 R >> >> {more} >>"
    );
    let page = Made::new("").with(&format!("/Annots [{all}]"));
    let objects: Vec<&str> = ["<< >>"].iter().chain(fields).copied().collect();
    made_with(&root, &[page], &objects)
}

fn place(top: u32, more: &str) -> String {
    format!(
        "<< /Type /Annot /Subtype /Widget /Rect [100 {} 300 {top}] {more} >>",
        top - 20
    )
}

struct Filled {
    file: Vec<u8>,
    form: Form,
    more: Vec<u8>,
}

impl Filled {
    fn open(file: Vec<u8>) -> Self {
        Self::unlock(file, "")
    }

    fn unlock(file: Vec<u8>, password: &str) -> Self {
        let pdf = Pdf::new_with_password(file.clone(), password).unwrap();
        let form = read_form(&pdf).unwrap();
        let more = Vec::new();
        Self { file, form, more }
    }

    fn act(&mut self, deed: &Deed) -> Done {
        loop {
            let mut wish = None;
            if !self.form.ask(deed, |it| wish = Some(it)) {
                break;
            }
            let font = typefaces::find(&wish.unwrap());
            self.form
                .take_font(font.map(|font| (font.data, font.index)));
        }
        let done = self.form.perform(deed);
        self.more = self.form.book().write(&self.file).unwrap();
        done
    }

    fn input(&self, index: usize) -> Input {
        self.form.inputs(0).swap_remove(index)
    }

    fn write(&mut self, index: usize, text: &str) -> Done {
        self.act(&Deed::Write(self.input(index), text.into()))
    }

    fn click(&mut self, index: usize) {
        self.act(&Deed::Click(self.input(index)));
    }

    fn whole(&self) -> Vec<u8> {
        [&self.file[..], &self.more].concat()
    }

    /// The same file, as somebody else would read it.
    fn again(&self) -> Self {
        Self::open(self.whole())
    }

    /// The names of the looks that boxes have at the moment.
    fn states(&self) -> Vec<String> {
        let state = |input: Input| {
            let dict = self.form.book.dict_at(&input.widget)?;
            let state = self.form.book.get(&dict, "AS")?;
            Some(String::from_utf8_lossy(state.as_name()?).into_owned())
        };
        let inputs = self.form.inputs(0).into_iter();
        inputs
            .map(|input| state(input).unwrap_or_default())
            .collect()
    }
}

#[test]
fn texts_are_there_after_reading_the_file_again() {
    let name = place(700, "/FT /Tx /T (name) /V (Before)");
    let short = place(600, "/FT /Tx /T (short) /MaxLen 3");
    let lines = place(500, "/FT /Tx /T (lines) /Ff 4096");
    let mut form = Filled::open(form_with("/NeedAppearances true", &[&name, &short, &lines]));
    assert_eq!(form.input(0).text, "Before");
    form.write(0, "Nguyễn Ơn");
    form.write(1, "abcd");
    form.write(2, "One\nTwo");
    let again = form.again();
    let texts: Vec<_> = again.form.inputs(0).into_iter().map(|it| it.text).collect();
    assert_eq!(texts, ["Nguyễn Ơn", "abc", "One\nTwo"]);
    assert!(again.form.inputs(0).iter().all(|input| !input.lacks_look));
    let place = again.form.place.clone();
    let about = again.form.book.dict_at(&place).unwrap();
    assert!(about.raw("NeedAppearances").is_none());
}

#[test]
fn only_the_end_of_the_file_changes() {
    let name = place(700, "/FT /Tx /T (name)");
    let mut form = Filled::open(form_with("", &[&name]));
    form.write(0, "First");
    let once = form.more.len();
    form.write(0, "Later");
    // What was added for the first text is not there any more.
    assert!(form.more.len() < once + 200);
    let whole = form.whole();
    assert!(whole.starts_with(&form.file));
    // One can go on with the filled copy.
    let mut again = form.again();
    again.write(0, "Last");
    assert_eq!(again.again().input(0).text, "Last");
}

#[test]
fn fields_in_several_places_show_the_same() {
    let field = "<< /FT /Tx /T (name) /Kids [12 0 R 13 0 R] >>";
    let (one, two) = (place(700, "/Parent 11 0 R"), place(600, "/Parent 11 0 R"));
    let mut form = Filled::open(form_with("", &[field, &one, &two]));
    assert_eq!(form.form.inputs(0).len(), 2);
    let done = form.write(0, "Both");
    assert!(form.form.inputs(0).iter().all(|input| done.has(input)));
    let again = form.again();
    assert_eq!(
        (again.input(0).text, again.input(1).text),
        ("Both".into(), "Both".into())
    );
}

#[test]
fn boxes_can_be_ticked() {
    let looks = |name: &str| format!("/AP << /N << /{name} 10 0 R /Off 10 0 R >> >> /AS /Off");
    let check = place(700, &format!("/FT /Btn /T (check) {}", looks("On")));
    let radio = "<< /FT /Btn /Ff 49152 /T (radio) /Kids [13 0 R 14 0 R] >>";
    let one = place(600, &format!("/Parent 12 0 R {}", looks("a")));
    let two = place(500, &format!("/Parent 12 0 R {}", looks("b")));
    let bare = place(400, "/FT /Btn /T (bare)");
    let mut form = Filled::open(form_with("", &[&check, radio, &one, &two, &bare]));
    assert_eq!(form.input(1).kind, Kind::Radio);
    form.click(0);
    form.click(1);
    assert_eq!(form.states(), ["On", "a", "Off", ""]);
    form.click(0);
    form.click(2);
    form.click(3);
    assert_eq!(form.again().states(), ["Off", "Off", "b", "Yes"]);
    // One of these always stays.
    form.click(2);
    form.click(3);
    assert_eq!(form.again().states(), ["Off", "Off", "b", "Off"]);
}

/// LaTeX makes a field of its own for each of the boxes that belong together, and does not say how they look.
#[test]
fn fields_with_the_same_name_are_one() {
    let bare = |name: &str| {
        format!("/FT /Btn /Ff 49152 /T (color) /AP << /N << /{name} << >> >> >> /V /Off")
    };
    let (one, two) = (place(700, &bare("red")), place(600, &bare("blue")));
    let mut form = Filled::open(form_with("", &[&one, &two]));
    let inputs = form.form.inputs(0);
    assert!(inputs.iter().all(|input| input.lacks_look));
    form.act(&Deed::Show(inputs));
    assert_eq!(form.again().states(), ["Off", "Off"]);
    form.click(0);
    assert_eq!(form.again().states(), ["red", "Off"]);
    form.click(1);
    let again = form.again();
    assert_eq!(again.states(), ["Off", "blue"]);
    assert!(again.form.inputs(0).iter().all(|input| !input.lacks_look));
}

/// Nobody could find an empty field of LaTeX if Ocelot did not draw its frame.
#[test]
fn empty_fields_get_the_frame_that_the_file_wants() {
    let framed = place(700, "/FT /Tx /T (a) /V () /MK << /BC [1 0 0] >>");
    let bare = place(600, "/FT /Tx /T (b) /V ()");
    let mut form = Filled::open(form_with("", &[&framed, &bare]));
    let inputs = form.form.inputs(0);
    let unseen = Form::without_look(inputs.iter());
    assert_eq!(unseen.len(), 1);
    assert_eq!(unseen[0].corners, inputs[0].corners);
    form.act(&Deed::Show(unseen));
    let again = form.again().form.inputs(0);
    assert!(again.iter().all(|input| !input.lacks_look));
}

#[test]
fn menus_keep_what_was_chosen() {
    let options = "/Opt [[(v) (Việt Nam)] [(d) (Germany)] (Other)]";
    let menu = place(
        700,
        &format!("/FT /Ch /Ff 131072 /T (menu) {options} /V (d)"),
    );
    let list = place(600, &format!("/FT /Ch /Ff 2097152 /T (list) {options}"));
    let mut form = Filled::open(form_with("", &[&menu, &list]));
    assert_eq!(
        (form.input(0).text, form.input(0).chosen),
        ("Germany".into(), vec![1])
    );
    form.act(&Deed::Choose(form.input(0), 0));
    for index in [2, 1, 0, 1] {
        form.act(&Deed::Choose(form.input(1), index));
    }
    let again = form.again();
    assert_eq!(
        (again.input(0).text, again.input(0).chosen),
        ("Việt Nam".into(), vec![0])
    );
    assert_eq!(again.input(1).chosen, [0, 2]);
}

#[test]
fn buttons_take_everything_back() {
    let name = place(700, "/FT /Tx /T (name) /DV (Usual)");
    let other = place(600, "/FT /Tx /T (other)");
    let button = place(
        500,
        "/FT /Btn /Ff 65536 /T (button) /A << /S /ResetForm /Fields [(name)] >>",
    );
    let send = place(400, "/FT /Btn /Ff 65536 /T (send) /A << /S /SubmitForm >>");
    let mut form = Filled::open(form_with("", &[&name, &other, &button, &send]));
    form.write(0, "New");
    form.write(1, "New");
    let Kind::Button(Press::Reset(named, are_others)) = form.input(2).kind else {
        panic!("{:?}", form.input(2).kind);
    };
    form.act(&Deed::Reset(named, are_others));
    let again = form.again();
    assert_eq!(
        (again.input(0).text, again.input(1).text),
        ("Usual".into(), "New".into())
    );
    assert!(matches!(form.input(3).kind, Kind::Button(Press::Unable(_))));
}

#[test]
fn people_learn_what_does_not_work() {
    let name = place(700, "/FT /Tx /T (name)");
    let signature = place(600, "/FT /Sig /T (signature) /V << /Type /Sig >>");
    let mut form = Filled::open(form_with("/SigFlags 1 /CO [11 0 R]", &[&name, &signature]));
    assert_eq!(form.write(0, "New").warnings.len(), 2);
    assert!(form.write(0, "Newer").warnings.is_empty());
    let form = Filled::open(form_with("/XFA [(template) 10 0 R]", &[]));
    assert!(form.form.is_foreign());
}

#[test]
fn broken_lists_of_objects_get_a_new_one() {
    let name = place(700, "/FT /Tx /T (name)");
    let mut file = form_with("", &[&name]);
    let start = file.windows(4).rposition(|it| it == b"xref").unwrap() - 5;
    let start = file[..start]
        .windows(5)
        .rposition(|it| it == b"xref\n")
        .unwrap();
    // Every object is somewhere else than the list says.
    file[start + 9..].fill(b' ');
    let end = "\ntrailer\n<< /Root 1 0 R >>\n%%EOF\n";
    file.extend(end.bytes());
    let mut form = Filled::open(file);
    assert!(form.form.book.file().is_repaired());
    form.write(0, "New");
    let again = form.again();
    assert!(!again.form.book.file().is_repaired());
    assert_eq!(again.input(0).text, "New");
}

/// What is added to an encrypted file has to be encrypted as well. These have `sesame` as their password.
#[test]
fn encrypted_forms_can_be_filled_in() {
    for file in [
        &include_bytes!("../locked/form-rc4.pdf")[..],
        include_bytes!("../locked/form-aes128.pdf"),
        include_bytes!("../locked/form-aes256.pdf"),
    ] {
        let mut form = Filled::unlock(file.to_vec(), "sesame");
        assert_eq!(form.input(0).text, "Before");
        form.write(0, "Ngọc");
        let has = |text: &[u8]| form.more.windows(text.len()).any(|part| part == text);
        assert!(has(b"endobj") && !has(b"FEFF004E"));
        let again = Filled::unlock(form.whole(), "sesame");
        assert_eq!(again.input(0).text, "Ngọc");
        // Its look is a packed drawing, which would be broken with a wrong key.
        let look = again.form.book.dict_at(&again.input(0).widget).unwrap();
        let look = again.form.book.get_dict(&look, "AP").unwrap();
        let Some(Value::Ref(id)) = look.raw("N") else {
            panic!("no look");
        };
        let look = again
            .form
            .book
            .file()
            .get::<hayro::hayro_syntax::object::Stream<'_>>(*id);
        let drawing = look.unwrap().decoded().unwrap().into_owned();
        assert!(String::from_utf8(drawing).unwrap().contains("/Tx BMC"));
    }
}

#[test]
fn authors_can_forbid_it_but_not_to_themselves() {
    let file = include_bytes!("../locked/form-forbidden.pdf").to_vec();
    assert!(Filled::open(file.clone()).form.problem.is_some());
    assert!(Filled::unlock(file, "boss").form.problem.is_none());
}

/// Fills in all fields of the files in `OCELOT_FORMS`, to look at the results with other programs.
#[test]
#[ignore = "is for trying out real files"]
fn real_forms_can_be_filled_in() {
    let from = std::env::var("OCELOT_FORMS").unwrap();
    let to = std::env::var("OCELOT_FILLED").unwrap();
    for file in std::fs::read_dir(from).unwrap() {
        let path = file.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if !name.ends_with(".pdf") {
            continue;
        }
        let bytes = std::fs::read(&path).unwrap();
        let Ok(pdf) = Pdf::new(bytes.clone()) else {
            println!("{name}: cannot be read");
            continue;
        };
        let count = pdf.pages().len();
        let Some(form) = read_form(&pdf) else {
            println!("{name}: no form");
            continue;
        };
        let more = Vec::new();
        let mut filled = Filled {
            file: bytes,
            form,
            more,
        };
        let start = std::time::Instant::now();
        let mut said = Vec::new();
        let (mut done, mut kinds) = (0, [0; 5]);
        for page in 0..count {
            for index in 0..filled.form.inputs(page).len() {
                let input = filled.form.inputs(page).swap_remove(index);
                let (kind, deed) = match &input.kind {
                    Kind::Text { .. } => (0, Deed::Write(input, format!("Nguyễn Ơn {index}"))),
                    Kind::Check => (1, Deed::Click(input)),
                    Kind::Radio => (2, Deed::Click(input)),
                    Kind::Menu { choices, .. } => {
                        let last = choices.len().min(2) - 1;
                        (3, Deed::Choose(input, last))
                    }
                    Kind::Button(_) => {
                        kinds[4] += 1;
                        continue;
                    }
                };
                kinds[kind] += 1;
                said.extend(filled.act(&deed).warnings);
                done += 1;
            }
        }
        let problem = filled.form.problem;
        let whole = filled.whole();
        let again = Pdf::new(whole.clone()).unwrap();
        assert_eq!(again.pages().len(), count, "{name}");
        println!(
            "{name}: {kinds:?} {done} in {:?}, {} more bytes, {problem:?} {said:?} foreign {}",
            start.elapsed(),
            filled.more.len(),
            filled.form.is_foreign()
        );
        std::fs::write(format!("{to}/{name}"), whole).unwrap();
    }
}

#[test]
fn fonts_are_replaced_by_similar_ones() {
    let style = |name| {
        let FontStyle {
            class,
            is_bold,
            is_italic,
        } = style_of(name, 0);
        (class, is_bold, is_italic)
    };
    assert_eq!(style("Helv"), (FontClass::Sans, false, false));
    assert_eq!(
        style("ABCDEF+TimesNewRomanPS-BoldItalicMT"),
        (FontClass::Serif, true, true)
    );
    assert_eq!(style("CourierNewPSMT"), (FontClass::Fixed, false, false));
    assert_eq!(style("HeBo"), (FontClass::Sans, true, false));
    assert_eq!(style("LiberationSans"), (FontClass::Sans, false, false));
    assert_eq!(style_of("F1", 2).class, FontClass::Serif);
}
