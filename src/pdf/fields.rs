//! The fields of a form in a PDF: what they are, and what happens when somebody fills them in. Each of them can be in several
//! places, which all show the same.

use std::collections::{BTreeSet, HashMap, HashSet};

use hayro::hayro_syntax::object::ObjectIdentifier as Id;

use hayro::hayro_syntax::xref::XRef;

use super::changes::{Book, Dict, Place, Value};
use super::letters::{Faces, Script};
use super::looks::{self, Frame, Hand, Words};
use crate::wire::{FontClass, FontStyle, FontWish};

/// More than this on one page are from a mistake.
const MOST_ON_PAGE: usize = 5000;
/// How many fields can be around another one.
const DEEPEST: usize = 32;
/// Nobody types more than this in a field.
const LONGEST: usize = 100_000;
/// What a box is called that nobody has ticked.
const OFF: &[u8] = b"Off";

/// What the flags of a field and of its places mean.
mod flags {
    pub const HIDDEN: u32 = 1 << 1;
    pub const NO_VIEW: u32 = 1 << 5;

    pub const READ_ONLY: u32 = 1;
    pub const LINES: u32 = 1 << 12;
    pub const PASSWORD: u32 = 1 << 13;
    pub const BOXES: u32 = 1 << 24;
    pub const STAYS_ON: u32 = 1 << 14;
    pub const RADIO: u32 = 1 << 15;
    pub const BUTTON: u32 = 1 << 16;
    pub const IN_UNISON: u32 = 1 << 25;
    pub const MENU: u32 = 1 << 17;
    pub const TYPES: u32 = 1 << 18;
    pub const SEVERAL: u32 = 1 << 21;
}

#[derive(Clone, PartialEq, Debug)]
pub enum Kind {
    Text {
        has_lines: bool,
        is_secret: bool,
        /// Whether each letter has its own box.
        has_boxes: bool,
        longest: Option<usize>,
    },
    Check,
    Radio,
    Menu {
        /// What is stored for each choice, and what people read.
        choices: Vec<(String, String)>,
        /// Whether all of them can be seen, and not only the chosen one.
        is_list: bool,
        several: bool,
    },
    /// Something that one can click, for this to happen.
    Button(Press),
}

#[derive(Clone, PartialEq, Debug)]
pub enum Press {
    /// Takes back what somebody has filled in: in the fields of a list, or in all others, or in all of them.
    Reset(Vec<Named>, bool),
    /// Ocelot cannot do this, for a reason.
    Unable(&'static str),
}

/// How a button says which field it means.
#[derive(Clone, PartialEq, Debug)]
pub enum Named {
    Name(String),
    Object(Id),
}

/// One place on a page where a field is.
#[derive(Clone, PartialEq, Debug)]
pub struct Input {
    /// What the page has, and the field that it belongs to. Mostly, this is the same.
    widget: Place,
    field: Place,
    /// Two corners of it, as the page has them.
    pub corners: [f64; 4],
    pub kind: Kind,
    pub is_read_only: bool,
    /// What is filled in as a text.
    pub text: String,
    /// The numbers of what is chosen in a menu.
    pub chosen: Vec<usize>,
    /// Whether the file does not say how it looks.
    lacks_look: bool,
}

/// What somebody does to a field.
#[derive(Clone, PartialEq, Debug)]
pub enum Deed {
    Write(Input, String),
    /// Ticks a box, or takes the tick away.
    Click(Input),
    Choose(Input, usize),
    Reset(Vec<Named>, bool),
    /// Gives these a look that have a value but no look.
    Show(Vec<Input>),
}

/// The form of a file.
pub struct Form {
    book: Book,
    place: Place,
    pages: Vec<Option<Id>>,
    faces: Faces,
    /// Fields that have the same name, although that should only be one field. LaTeX writes such files.
    twins: HashMap<Place, Vec<Place>>,
    /// What was added to the file for the look of a place, which gets useless with the next one.
    added: HashMap<Place, Vec<Value>>,
    /// Why nobody may fill it in.
    pub problem: Option<&'static str>,
    /// What somebody has to know who fills it in.
    pub warnings: Vec<&'static str>,
    /// Whether it is in a format that only programs of Adobe know.
    is_foreign: bool,
}

/// What a deed has come to.
pub struct Done {
    /// The places that look different now.
    widgets: HashSet<Place>,
    pub warnings: Vec<&'static str>,
}

impl Done {
    pub fn has(&self, input: &Input) -> bool {
        self.widgets.contains(&input.widget)
    }
}

impl Form {
    /// Reads the form, if there is one. The pages are given by their numbers as objects.
    pub fn read(book: Book, pages: Vec<Option<Id>>) -> Option<Self> {
        let root = book.root();
        let place = book.below(&root, "AcroForm")?;
        let form = book.dict_at(&place)?;
        let mut warnings = Vec::new();
        let has_signatures = || {
            let fields = book.fields(&place);
            fields.iter().any(|(_, place)| {
                let dict = book.dict_at(place).unwrap_or_default();
                let kind = inherited(&book, &dict, "FT");
                kind.is_some_and(|kind| kind.as_name() == Some(b"Sig"))
                    && book.get(&dict, "V").is_some()
            })
        };
        let sealed = seal(&book, &root);
        if sealed.is_some() || book.get_flags(&form, "SigFlags") & 1 != 0 && has_signatures() {
            warnings.push("This PDF is signed, and your changes can make that invalid");
        }
        if !book.get_list(&form, "CO").is_empty() {
            warnings.push("Ocelot does not calculate sums in forms");
        }
        let problem = match sealed {
            Some(1) => Some("This PDF is signed, so that nobody can change it"),
            _ if !may_fill(&book) => Some("The author of this PDF does not allow filling it in"),
            _ => None,
        };
        let is_foreign = form.raw("XFA").is_some();
        let mut by_name: HashMap<String, Vec<Place>> = HashMap::new();
        for (name, field) in book.fields(&place) {
            by_name.entry(name).or_default().push(field);
        }
        let twins = by_name.into_values().filter(|fields| fields.len() > 1);
        let twins = twins.flat_map(|fields| {
            fields
                .clone()
                .into_iter()
                .map(move |it| (it, fields.clone()))
        });
        let twins = twins.collect();
        Some(Self {
            book,
            place,
            pages,
            faces: Faces::default(),
            twins,
            added: HashMap::new(),
            problem,
            warnings,
            is_foreign,
        })
    }

    /// Whether the fields are in a part of the file that Ocelot cannot read.
    pub fn is_foreign(&self) -> bool {
        self.is_foreign && self.book.fields(&self.place).is_empty()
    }

    /// The fields on a page.
    pub fn inputs(&self, page: usize) -> Vec<Input> {
        let page = self.pages.get(page).copied().flatten();
        let notes = page.and_then(|page| self.book.below(&page.into(), "Annots"));
        let notes = notes.map_or(Vec::new(), |notes| self.book.all_in(&notes));
        let notes = notes.into_iter().take(MOST_ON_PAGE);
        notes.filter_map(|place| self.input(place)).collect()
    }

    fn input(&self, widget: Place) -> Option<Input> {
        let book = &self.book;
        let dict = book.dict_at(&widget)?;
        if book.get(&dict, "Subtype")?.as_name() != Some(b"Widget") {
            return None;
        }
        if book.get_flags(&dict, "F") & (flags::HIDDEN | flags::NO_VIEW) != 0 {
            return None;
        }
        let corners = book.get_numbers(&dict, "Rect").try_into().ok()?;
        let field = self.field_of(&widget);
        let of_kind = inherited(book, &dict, "FT")?;
        let its = inherited(book, &dict, "Ff").and_then(|its| its.as_number());
        let its = its.unwrap_or(0.0) as i64 as u32;
        let value = inherited(book, &dict, "V").unwrap_or(Value::Null);
        let choices = self.choices(&dict);
        let (mut text, mut chosen) = (value.as_text().unwrap_or_default(), Vec::new());
        let kind = match of_kind.as_name()? {
            b"Btn" if its & flags::BUTTON != 0 => Kind::Button(self.press(&dict)?),
            b"Btn" if its & flags::RADIO != 0 => Kind::Radio,
            b"Btn" => Kind::Check,
            // A menu where one can only type is a field like any other.
            b"Ch" if choices.is_empty() && its & flags::TYPES != 0 => Kind::Text {
                has_lines: false,
                is_secret: false,
                has_boxes: false,
                longest: None,
            },
            b"Ch" => {
                let values = match &value {
                    Value::List(list) => list.iter().map(|it| book.resolve(it)).collect(),
                    value => vec![value.clone()],
                };
                let values: Vec<_> = values.iter().filter_map(Value::as_text).collect();
                let is_chosen = |choice: &(String, String)| {
                    values.iter().any(|it| *it == choice.0 || *it == choice.1)
                };
                let all = choices.iter().enumerate();
                chosen = all
                    .filter(|(_, it)| is_chosen(it))
                    .map(|(index, _)| index)
                    .collect();
                let is_list = its & flags::MENU == 0;
                if let [first, ..] = chosen[..] {
                    text.clone_from(&choices[first].1);
                }
                Kind::Menu {
                    choices,
                    is_list,
                    several: is_list && its & flags::SEVERAL != 0,
                }
            }
            b"Tx" => {
                let longest = inherited(book, &dict, "MaxLen").and_then(|most| most.as_number());
                let longest = longest.filter(|most| *most > 0.0).map(|most| most as usize);
                let has_lines = its & flags::LINES != 0;
                let is_secret = its & flags::PASSWORD != 0;
                Kind::Text {
                    has_lines,
                    is_secret,
                    has_boxes: its & flags::BOXES != 0 && longest.is_some() && !has_lines,
                    longest: longest.map(|most| most.min(LONGEST)),
                }
            }
            b"Sig" => Kind::Button(Press::Unable(match book.get(&dict, "V") {
                Some(_) => "This is signed. Ocelot cannot check signatures",
                None => "Ocelot cannot sign PDFs",
            })),
            _ => return None,
        };
        let is_empty = match &kind {
            Kind::Menu { is_list: true, .. } => false,
            _ => text.is_empty(),
        };
        let look = book
            .get_dict(&dict, "AP")
            .and_then(|looks| book.get(&looks, "N"));
        // LaTeX leaves it to the reader to draw the frames of empty fields, and nobody could find them without.
        let frame = book.get_dict(&dict, "MK").unwrap_or_default();
        let has_frame = ["BC", "BG"]
            .iter()
            .any(|color| !book.get_numbers(&frame, color).is_empty());
        let lacks_look = match kind {
            Kind::Check | Kind::Radio => !self.has_mark(&dict),
            Kind::Button(_) => false,
            _ => look.is_none() && (!is_empty || has_frame),
        };
        Some(Input {
            widget,
            field,
            corners,
            kind,
            is_read_only: its & flags::READ_ONLY != 0,
            text: text.replace("\r\n", "\n").replace('\r', "\n"),
            chosen,
            lacks_look,
        })
    }

    /// The field that a place belongs to, which is the first one around it that has a name.
    fn field_of(&self, widget: &Place) -> Place {
        let mut place = widget.clone();
        for _ in 0..DEEPEST {
            let dict = self.book.dict_at(&place).unwrap_or_default();
            if dict.raw("T").is_some() {
                return place;
            }
            match self.book.below(&place, "Parent") {
                Some(parent) => place = parent,
                None => break,
            }
        }
        widget.clone()
    }

    fn choices(&self, dict: &Dict) -> Vec<(String, String)> {
        let Some(Value::List(all)) = inherited(&self.book, dict, "Opt") else {
            return Vec::new();
        };
        let text = |value: &Value| self.book.resolve(value).as_text().unwrap_or_default();
        let choices = all.iter().map(|choice| match self.book.resolve(choice) {
            Value::List(pair) if pair.len() > 1 => (text(&pair[0]), text(&pair[1])),
            Value::List(pair) => {
                let only = pair.first().map_or(String::new(), text);
                (only.clone(), only)
            }
            only => {
                let only = text(&only);
                (only.clone(), only)
            }
        });
        choices.collect()
    }

    /// What a button does. Nothing if it only leads somewhere, as links do.
    fn press(&self, dict: &Dict) -> Option<Press> {
        let book = &self.book;
        let action = book.get_dict(dict, "A")?;
        let kind = book.get(&action, "S")?;
        Some(match kind.as_name()? {
            b"URI" | b"GoTo" => return None,
            b"ResetForm" => {
                let fields = book.get_list(&action, "Fields");
                let fields = fields.iter().filter_map(|field| match field {
                    Value::Ref(id) => Some(Named::Object(*id)),
                    field => field.as_text().map(Named::Name),
                });
                let fields: Vec<_> = fields.collect();
                let are_others = book.get_flags(&action, "Flags") & 1 != 0 || fields.is_empty();
                Press::Reset(fields, are_others)
            }
            b"SubmitForm" => Press::Unable("Ocelot cannot send this form, only save it"),
            b"JavaScript" => {
                Press::Unable("This button needs a script, which Ocelot does not run in PDFs")
            }
            _ => Press::Unable("Ocelot cannot do what this button is for"),
        })
    }

    /// The places that have a value but no look, so that nobody would see it.
    pub fn without_look<'a>(inputs: impl Iterator<Item = &'a Input>) -> Vec<Input> {
        inputs.filter(|input| input.lacks_look).cloned().collect()
    }

    /// The field and all others with its name.
    fn twins(&self, field: &Place) -> Vec<Place> {
        let twins = self.twins.get(field).cloned();
        twins.unwrap_or_else(|| vec![field.clone()])
    }

    /// Changes the value of a field.
    fn change(&mut self, field: &Place, change: impl Fn(&mut Dict)) {
        for field in self.twins(field) {
            self.book.change(&field, &change);
        }
    }

    /// All places where a field is.
    fn widgets(&self, field: &Place) -> Vec<Place> {
        let twins = self.twins(field).into_iter();
        twins.flat_map(|field| self.own_widgets(field)).collect()
    }

    fn own_widgets(&self, field: Place) -> Vec<Place> {
        let book = &self.book;
        let below = book
            .below(&field, "Kids")
            .map_or(Vec::new(), |kids| book.all_in(&kids));
        let is_place = |it: &Place| book.dict_at(it).is_some_and(|dict| dict.raw("T").is_none());
        let below: Vec<_> = below.into_iter().filter(is_place).collect();
        match below.is_empty() {
            true => vec![field],
            false => below,
        }
    }

    /// Asks Ocelot for a font for what a deed writes. Tells whether one has to wait for it.
    pub fn ask(&mut self, deed: &Deed, mut send: impl FnMut(FontWish)) -> bool {
        let texts: Vec<(FontStyle, String)> = match deed {
            Deed::Write(input, text) => {
                let text = match input.kind {
                    Kind::Text {
                        is_secret: true, ..
                    } => "*".to_owned(),
                    _ => text.clone(),
                };
                vec![(self.style(&input.widget), text)]
            }
            Deed::Choose(input, _) => vec![(self.style(&input.widget), needed(input))],
            Deed::Show(inputs) => {
                let inputs = inputs.iter().map(|it| (self.style(&it.widget), needed(it)));
                inputs.collect()
            }
            Deed::Click(_) => Vec::new(),
            Deed::Reset(..) => {
                let fields = self.meant(deed).into_iter();
                let first = fields.filter_map(|field| {
                    let widget = self.widgets(&field).into_iter().next()?;
                    let dict = self.book.dict_at(&widget)?;
                    let usual = inherited(&self.book, &dict, "DV").and_then(|it| it.as_text());
                    let choices = needed(&self.input(widget.clone())?);
                    Some((self.style(&widget), usual.unwrap_or_default() + &choices))
                });
                first.collect()
            }
        };
        let mut texts = texts.into_iter();
        texts.any(|(style, text)| self.faces.ask(style, &text, &mut send))
    }

    /// Whether Ocelot has yet to send a font.
    pub fn waits(&self) -> bool {
        self.faces.waits()
    }

    /// Whether somebody who reads the new file finds there what was filled in.
    pub fn agrees(&self, file: &XRef, deed: &Deed) -> bool {
        let (Deed::Write(input, _) | Deed::Click(input) | Deed::Choose(input, _)) = deed else {
            return true;
        };
        let value = |book: &Book| {
            let field = book.dict_at(&input.field)?;
            book.get(&field, "V")
        };
        value(&Book::new(file)) == value(&self.book)
    }

    /// Takes a font that Ocelot has found.
    pub fn take_font(&mut self, font: Option<(Vec<u8>, u32)>) {
        self.faces.take(font);
    }

    /// The fields that are about to be reset.
    fn meant(&self, deed: &Deed) -> Vec<Place> {
        let Deed::Reset(named, are_others) = deed else {
            return Vec::new();
        };
        let fields = self.book.fields(&self.place).into_iter();
        let fields = fields.filter(|(name, place)| {
            let is_named = named.iter().any(|named| match named {
                Named::Name(other) => {
                    let rest = name.strip_prefix(other.as_str());
                    rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
                }
                Named::Object(id) => *place == Place::from(*id),
            });
            is_named != *are_others
        });
        fields.map(|(_, place)| place).collect()
    }

    /// Changes the file. What could not be drawn is among the warnings.
    pub fn perform(&mut self, deed: &Deed) -> Done {
        let before: BTreeSet<_> = self.warnings.iter().copied().collect();
        let mut done = Done {
            widgets: HashSet::new(),
            warnings: Vec::new(),
        };
        match deed {
            Deed::Write(input, text) => {
                let text: String = match &input.kind {
                    Kind::Text { longest, .. } => {
                        text.chars().take(longest.unwrap_or(LONGEST)).collect()
                    }
                    _ => text.clone(),
                };
                if self.faces.lack(&text) {
                    done.warnings
                        .push("No font on this computer has all of these letters");
                }
                self.change(&input.field, |field| {
                    field.set("V", Value::text(&text));
                    // The same text with its looks, which only programs of Adobe write.
                    field.remove("RV");
                });
                self.show_all(&input.field, &mut done);
            }
            Deed::Choose(input, index) => self.choose(input, *index, &mut done),
            Deed::Click(input) => self.click(input, &mut done),
            Deed::Reset(..) => {
                for field in self.meant(deed) {
                    self.reset(&field, &mut done);
                }
            }
            Deed::Show(inputs) => {
                for input in inputs {
                    self.show(&input.widget, &mut done);
                }
                return done;
            }
        }
        // Others would show the old values, or draw everything again in their own way.
        self.book.change(&self.place, |form| {
            form.remove("XFA");
            form.remove("NeedAppearances");
        });
        let root = self.book.root();
        if let Some(rights) = self.book.below(&root, "Perms") {
            // Adobe's programs refuse changed files that others have signed for them.
            self.book.change(&rights, |rights| {
                rights.remove("UR3");
            });
        }
        done.warnings.extend(before);
        self.warnings.clear();
        done
    }

    fn choose(&mut self, input: &Input, index: usize, done: &mut Done) {
        let Kind::Menu {
            choices,
            is_list,
            several,
        } = &input.kind
        else {
            return;
        };
        if index >= choices.len() {
            return;
        }
        let mut chosen = input.chosen.clone();
        if !several {
            chosen = vec![index];
        } else if chosen.contains(&index) {
            chosen.retain(|other| *other != index);
        } else {
            chosen.push(index);
            chosen.sort_unstable();
        }
        let values: Vec<Value> = chosen
            .iter()
            .map(|it| Value::text(&choices[*it].0))
            .collect();
        let value = match &values[..] {
            [] => Value::Null,
            [only] => only.clone(),
            _ => Value::List(values),
        };
        let numbers = Value::numbers(chosen.iter().map(|it| *it as f64));
        self.change(&input.field, |field| {
            field.set("V", value.clone());
            match is_list {
                true => field.set("I", numbers.clone()),
                false => drop(field.remove("I")),
            }
        });
        self.show_all(&input.field, done);
    }

    /// What a box is called when it is ticked.
    fn name_on(&self, widget: &Dict) -> Vec<u8> {
        let looks = self.book.get_dict(widget, "AP");
        let looks = looks.and_then(|looks| self.book.get_dict(&looks, "N"));
        let name = looks.and_then(|looks| {
            let mut names = looks.keys().filter(|name| *name != OFF);
            names.next().map(<[u8]>::to_vec)
        });
        let own = || {
            let state = self.book.get(widget, "AS")?;
            state
                .as_name()
                .filter(|name| *name != OFF)
                .map(<[u8]>::to_vec)
        };
        name.or_else(own).unwrap_or_else(|| b"Yes".to_vec())
    }

    fn is_on(&self, widget: &Dict) -> bool {
        let state = self.book.get(widget, "AS");
        let state = state.or_else(|| inherited(&self.book, widget, "V"));
        state.is_some_and(|state| state.as_name() == Some(&self.name_on(widget)))
    }

    fn click(&mut self, input: &Input, done: &mut Done) {
        let Some(dict) = self.book.dict_at(&input.widget) else {
            return;
        };
        let its = inherited(&self.book, &dict, "Ff").and_then(|its| its.as_number());
        let its = its.unwrap_or(0.0) as i64 as u32;
        let is_radio = input.kind == Kind::Radio;
        let is_on = self.is_on(&dict);
        if is_on && is_radio && its & flags::STAYS_ON != 0 {
            return;
        }
        let name = if is_on {
            OFF.to_vec()
        } else {
            self.name_on(&dict)
        };
        // Two radio buttons can have the same name without belonging together.
        let only = (is_radio && its & flags::IN_UNISON == 0).then_some(&input.widget);
        self.tick(&input.field, &name, only, done);
    }

    /// Ticks the boxes of a field that have this name, or the only one that counts, and no others.
    fn tick(&mut self, field: &Place, name: &[u8], only: Option<&Place>, done: &mut Done) {
        self.change(field, |field| field.set("V", Value::name(name)));
        for widget in self.widgets(field) {
            let Some(dict) = self.book.dict_at(&widget) else {
                continue;
            };
            let is_it = only.is_none_or(|only| *only == widget) && self.name_on(&dict) == name;
            let state = if is_it { name } else { OFF };
            let was = self.book.get(&dict, "AS");
            if was.as_ref().and_then(Value::as_name) != Some(state) {
                done.widgets.insert(widget.clone());
            }
            self.book
                .change(&widget, |widget| widget.set("AS", Value::name(state)));
            self.mark(&widget, done);
        }
    }

    /// Draws a box if the file does not say how it looks.
    fn mark(&mut self, widget: &Place, done: &mut Done) {
        let Some(dict) = self.book.dict_at(widget) else {
            return;
        };
        if self.book.get(&dict, "AS").is_none() {
            let name = if self.is_on(&dict) {
                self.name_on(&dict)
            } else {
                OFF.to_vec()
            };
            self.book
                .change(widget, |widget| widget.set("AS", Value::name(name)));
        }
        if self.has_mark(&dict) {
            return;
        }
        let its = inherited(&self.book, &dict, "Ff").and_then(|its| its.as_number());
        let is_radio = its.unwrap_or(0.0) as i64 as u32 & flags::RADIO != 0;
        let letter = self.book.get_dict(&dict, "MK");
        let letter = letter.and_then(|its| self.book.get_text(&its, "CA"));
        let letter = letter.unwrap_or_else(|| if is_radio { "l" } else { "4" }.to_owned());
        let Some(frame) = self.frame(&dict) else {
            return;
        };
        let name = self.name_on(&dict);
        let on = self.book.add(frame.mark(true, &letter));
        let off = self.book.add(frame.mark(false, &letter));
        let mut states = Dict::default().with("Off", off);
        states.set(&name, on);
        let looks = Dict::default().with("N", Value::Dict(states));
        self.book
            .change(widget, |widget| widget.set("AP", Value::Dict(looks)));
        done.widgets.insert(widget.clone());
    }

    /// Whether the file says how a box looks that somebody has ticked. Some files only have the name for that.
    fn has_mark(&self, widget: &Dict) -> bool {
        let looks = self.book.get_dict(widget, "AP");
        let states = looks.and_then(|looks| self.book.get_dict(&looks, "N"));
        let look = states.and_then(|states| self.book.get(&states, self.name_on(widget)));
        match look {
            Some(Value::Stream(about, _)) => {
                let sides = self.book.get_numbers(&about, "BBox");
                matches!(sides[..], [x0, y0, x1, y1] if x0 != x1 && y0 != y1)
            }
            _ => false,
        }
    }

    fn reset(&mut self, field: &Place, done: &mut Done) {
        let Some(dict) = self.book.dict_at(field) else {
            return;
        };
        let usual = inherited(&self.book, &dict, "DV");
        let kind = inherited(&self.book, &dict, "FT");
        let its = inherited(&self.book, &dict, "Ff").and_then(|its| its.as_number());
        let its = its.unwrap_or(0.0) as i64 as u32;
        match kind.as_ref().and_then(Value::as_name) {
            Some(b"Btn") if its & flags::BUTTON == 0 => {
                let name = usual.as_ref().and_then(Value::as_name).unwrap_or(OFF);
                self.tick(field, name, None, done);
            }
            Some(b"Tx" | b"Ch") => {
                let usual = usual.unwrap_or(Value::Null);
                self.change(field, |field| {
                    field.set("V", usual.clone());
                    field.remove("I");
                    field.remove("RV");
                });
                self.show_all(field, done);
            }
            _ => {}
        }
    }

    /// Draws a field with what it says now, wherever it is.
    fn show_all(&mut self, field: &Place, done: &mut Done) {
        for widget in self.widgets(field) {
            self.show(&widget, done);
        }
    }

    fn show(&mut self, widget: &Place, done: &mut Done) {
        let Some((dict, input)) = (self.book.dict_at(widget)).zip(self.input(widget.clone()))
        else {
            return;
        };
        if matches!(input.kind, Kind::Check | Kind::Radio) {
            return self.mark(widget, done);
        }
        let Some(frame) = self.frame(&dict) else {
            return;
        };
        let hand = self.hand(&dict);
        let labels: Vec<String>;
        let text = shown(&input);
        let words = match &input.kind {
            Kind::Text {
                has_boxes: true,
                longest: Some(longest),
                ..
            } => Words::Boxes(&text, *longest),
            Kind::Text {
                has_lines: true, ..
            } => Words::Lines(&text),
            Kind::Menu {
                choices,
                is_list: true,
                ..
            } => {
                labels = choices.iter().map(|(_, label)| label.clone()).collect();
                let first = inherited(&self.book, &dict, "TI").and_then(|it| it.as_number());
                let first = first.map_or(0, |first| first as usize);
                Words::List(&labels, &input.chosen, first)
            }
            Kind::Button(_) => return,
            _ => Words::Line(&text),
        };
        for old in self.added.remove(widget).unwrap_or_default() {
            self.book.drop_added(&old);
        }
        let mut script = Script::new(&self.faces, hand.style);
        let content = looks::write(&frame, &hand, &words, &mut script, &self.faces);
        let (fonts, mut added) = script.finish(&mut self.book);
        let look = self.book.add(looks::finish(&frame, &content, fonts));
        added.push(look.clone());
        self.added.insert(widget.clone(), added);
        let looks = Dict::default().with("N", look);
        self.book.change(widget, |widget| {
            widget.set("AP", Value::Dict(looks));
            widget.remove("AS");
        });
        done.widgets.insert(widget.clone());
    }

    /// What is around the text of a place.
    fn frame(&self, widget: &Dict) -> Option<Frame> {
        let book = &self.book;
        let [x0, y0, x1, y1] = book.get_numbers(widget, "Rect")[..] else {
            return None;
        };
        let how = book.get_dict(widget, "MK").unwrap_or_default();
        let line = book.get_dict(widget, "BS").unwrap_or_default();
        let old = book.get_numbers(widget, "Border");
        let width = book.get_number(&line, "W").or_else(|| old.get(2).copied());
        let kind = book.get(&line, "S");
        Some(Frame {
            size: ((x1 - x0).abs(), (y1 - y0).abs()),
            turned: book.get_number(&how, "R").unwrap_or(0.0).rem_euclid(360.0) as u16,
            back: book.get_numbers(&how, "BG"),
            edge: book.get_numbers(&how, "BC"),
            edge_width: width.unwrap_or(1.0).clamp(0.0, 20.0),
            is_underlined: kind.is_some_and(|kind| kind.as_name() == Some(b"U")),
        })
    }

    fn style(&self, widget: &Place) -> FontStyle {
        let dict = self.book.dict_at(widget);
        dict.map_or_else(FontStyle::default, |dict| self.hand(&dict).style)
    }

    /// How the letters of a place look.
    fn hand(&self, widget: &Dict) -> Hand {
        let book = &self.book;
        let form = book.dict_at(&self.place).unwrap_or_default();
        let how = inherited(book, widget, "DA").or_else(|| book.get(&form, "DA"));
        let (font, size, color) =
            looks::read_hand(&how.and_then(|how| how.as_text()).unwrap_or_default());
        let side = inherited(book, widget, "Q").or_else(|| book.get(&form, "Q"));
        let side = side.and_then(|side| side.as_number()).unwrap_or(0.0);
        let fonts = book
            .get_dict(&form, "DR")
            .and_then(|parts| book.get_dict(&parts, "Font"));
        let about = fonts
            .and_then(|fonts| book.get_dict(&fonts, &font))
            .unwrap_or_default();
        let name = book.get(&about, "BaseFont");
        let name = name
            .as_ref()
            .and_then(Value::as_name)
            .map(String::from_utf8_lossy);
        let name = name.map_or(font.clone(), |name| name.into_owned());
        let more = book.get_dict(&about, "FontDescriptor").unwrap_or_default();
        Hand {
            style: style_of(&name, book.get_flags(&more, "Flags")),
            size,
            color,
            side: side.clamp(0.0, 2.0) as u8,
        }
    }

    pub fn book(&mut self) -> &mut Book {
        &mut self.book
    }
}

/// What one reads in a field.
fn shown(input: &Input) -> String {
    match &input.kind {
        Kind::Text {
            is_secret: true, ..
        } => "*".repeat(input.text.chars().count()),
        _ => input.text.clone(),
    }
}

/// The letters that a field can show without anybody typing some.
fn needed(input: &Input) -> String {
    match &input.kind {
        Kind::Menu { choices, .. } => choices.iter().map(|(_, label)| label.as_str()).collect(),
        _ => shown(input),
    }
}

/// What a field or one of those around it says.
fn inherited(book: &Book, dict: &Dict, key: &str) -> Option<Value> {
    let mut dict = dict.clone();
    for _ in 0..DEEPEST {
        if let Some(value) = book.get(&dict, key) {
            return Some(value);
        }
        dict = book.get_dict(&dict, "Parent")?;
    }
    None
}

/// How much somebody who has signed the whole file allows: one means nothing at all.
fn seal(book: &Book, root: &Place) -> Option<u32> {
    let root = book.dict_at(root)?;
    let signature = book.get_dict(&book.get_dict(&root, "Perms")?, "DocMDP")?;
    let parts = book.get_list(&signature, "Reference");
    let first = book.resolve(parts.first()?);
    let rules = book.get_dict(first.as_dict()?, "TransformParams");
    let level = rules.and_then(|rules| book.get_number(&rules, "P"));
    Some(level.unwrap_or(2.0) as u32)
}

/// Whether the author allows filling in the form. Whoever knows the password of the owner may do everything.
fn may_fill(book: &Book) -> bool {
    const CHANGE_NOTES: u32 = 1 << 5;
    const FILL_IN: u32 = 1 << 8;
    let file = book.file();
    if file.encryption().is_none_or(|it| it.is_owner()) {
        return true;
    }
    let trailer = file.trailer();
    let rules = trailer.and_then(|trailer| {
        let rules = trailer.get_ref("Encrypt");
        match rules {
            Some(id) => file.get(id.into()),
            None => trailer.get::<hayro::hayro_syntax::object::Dict<'_>>("Encrypt"),
        }
    });
    let Some(rules) = rules else { return true };
    let number = |key: &str| {
        let number = rules.get::<hayro::hayro_syntax::object::Number>(key);
        number.map_or(0, |number| number.as_i64())
    };
    let wanted = match number("R") {
        ..=2 => CHANGE_NOTES,
        _ => CHANGE_NOTES | FILL_IN,
    };
    number("P") as u32 & wanted != 0
}

/// Which kind of letters comes closest to those of a font.
fn style_of(name: &str, flags: u32) -> FontStyle {
    const FIXED: u32 = 1;
    const SERIF: u32 = 1 << 1;
    const ITALIC: u32 = 1 << 6;
    const BOLD: u32 = 1 << 18;
    let name = name.rsplit('+').next().unwrap_or(name).to_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| name.contains(word));
    let class = if flags & FIXED != 0 || has(&["cour", "mono", "consol", "typewriter"]) {
        FontClass::Fixed
    } else if has(&["sans", "arial", "helv"]) {
        FontClass::Sans
    } else if flags & SERIF != 0
        || has(&[
            "tim", "tir", "tibo", "tiit", "serif", "roman", "georgia", "garamond", "book", "cmr",
        ])
    {
        FontClass::Serif
    } else {
        FontClass::Sans
    };
    FontStyle {
        class,
        is_bold: flags & BOLD != 0 || has(&["bold", "black", "heavy", "hebo", "tibo", "cobo"]),
        is_italic: flags & ITALIC != 0 || has(&["italic", "oblique", "tiit", "heob"]),
    }
}

#[cfg(test)]
mod tests;
