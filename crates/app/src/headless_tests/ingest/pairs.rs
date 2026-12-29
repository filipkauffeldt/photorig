use photorig_core::ColorLabel;
use photorig_preview::RgbaImage;

use super::watched::{app_with_a_watched_folder, close, reopen, wait_for_the_row};
use super::*;
use crate::facts::tests::FRAMED_IN_THE_MIDDLE;
use crate::headless_tests::durable_uploads::{
    PASSWORD, address_nobody_listens_on, keychain_destination,
};
use crate::headless_tests::ftp_server::{ScriptedFtpServer, ServerBehavior};
use crate::metadata::{EditedPhotos, SidecarStore};
use crate::send::SendOptions;
use crate::state::{UploadMark, UploadPhase};
use crate::work_gate::WorkGate;

mod auto_send;

const RAW: &str = "IMG_0001.NEF";
const JPEG: &str = "IMG_0001.JPG";

#[derive(Clone, Copy)]
enum HalfOf {
    Raw,
    Jpeg,
}

impl HalfOf {
    fn name(self) -> &'static str {
        match self {
            Self::Raw => RAW,
            Self::Jpeg => JPEG,
        }
    }

    fn other(self) -> Self {
        match self {
            Self::Raw => Self::Jpeg,
            Self::Jpeg => Self::Raw,
        }
    }
}

enum Value {
    Text(&'static str),
    Short(u16),
    Long(u32),
    Bytes(Vec<u8>),
    Fractions([u32; 4], u32),
}

fn directory(tags: &[(u16, Value)], start: usize) -> Vec<u8> {
    let values_start = start + 2 + tags.len() * 12 + 4;
    let mut entries = (tags.len() as u16).to_le_bytes().to_vec();
    let mut values = Vec::new();
    for (tag, value) in tags {
        let (kind, count, bytes) = match value {
            Value::Text(text) => (2u16, text.len() + 1, [text.as_bytes(), &[0]].concat()),
            Value::Short(number) => (3, 1, number.to_le_bytes().to_vec()),
            Value::Long(number) => (4, 1, number.to_le_bytes().to_vec()),
            Value::Bytes(bytes) => (7, bytes.len(), bytes.clone()),
            Value::Fractions(numerators, denominator) => {
                let pairs = numerators.map(|numerator| [numerator, *denominator]);
                let bytes = pairs
                    .as_flattened()
                    .iter()
                    .flat_map(|part| part.to_le_bytes());
                (5, numerators.len(), bytes.collect())
            }
        };
        entries.extend(tag.to_le_bytes());
        entries.extend(kind.to_le_bytes());
        entries.extend((count as u32).to_le_bytes());
        if bytes.len() <= 4 {
            entries.extend(&bytes);
            entries.extend(vec![0; 4 - bytes.len()]);
        } else {
            entries.extend(((values_start + values.len()) as u32).to_le_bytes());
            values.extend(bytes);
        }
    }
    entries.extend([0; 4]);
    entries.extend(values);
    entries
}

fn rating_packet(stars: u8) -> String {
    format!(
        "<?xpacket begin=\"\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?><x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\"><rdf:Description rdf:about=\"\" xmlns:xmp=\"http://ns.adobe.com/xap/1.0/\"><xmp:Rating>{stars}</xmp:Rating></rdf:Description></rdf:RDF></x:xmpmeta>"
    )
}

// A TIFF as cameras lay it out: the main directory, which may hold a preview, then the Exif one.
fn exif_of(shot: u8, preview: &[u8], in_camera: InCamera) -> Vec<u8> {
    const HEADER: &[u8] = b"II*\0\x08\0\0\0";
    let taken = ["2026:12:01 14:00:01", "2026:12:01 14:00:02"][usize::from(shot - 1)];
    let main = |exif_start: u32, preview_start: u32| {
        let mut tags = vec![
            (0x010F, Value::Text("NIKON CORPORATION")),
            (0x0110, Value::Text("NIKON Z 6")),
            (
                0x013B,
                Value::Text(if in_camera.signed { "Alex Example" } else { "" }),
            ),
            (0x0201, Value::Long(preview_start)),
            (0x0202, Value::Long(preview.len() as u32)),
        ];
        if let Some(stars) = in_camera.rating {
            tags.push((0x02BC, Value::Bytes(rating_packet(stars).into_bytes())));
        }
        if in_camera.signed {
            tags.push((0x8298, Value::Text("(c) Alex Example")));
        }
        tags.push((0x8769, Value::Long(exif_start)));
        if in_camera.framed {
            // why: DNGVersion lets DefaultUserCrop frame it as FRAMED_IN_THE_MIDDLE
            tags.push((0xC612, Value::Bytes(vec![1, 4, 0, 0])));
            tags.push((0xC7B5, Value::Fractions([1, 2, 9, 8], 10)));
        }
        directory(&tags, HEADER.len())
    };
    let exif_start = HEADER.len() + main(0, 0).len();
    let exif = directory(
        &[
            (0x8827, Value::Short(100)),
            (0x9003, Value::Text(taken)),
            (0x9291, Value::Text("07")),
            (0xA431, Value::Text("2001234")),
        ],
        exif_start,
    );
    let preview_start = exif_start + exif.len();
    [
        HEADER,
        &main(exif_start as u32, preview_start as u32),
        &exif,
        preview,
    ]
    .concat()
}

fn picture_of(shot: u8) -> Vec<u8> {
    let colour = [[40, 90, 160, 255], [160, 110, 40, 255]][usize::from(shot - 1)];
    let image = RgbaImage {
        width: 480,
        height: 320,
        pixels: colour.repeat(480 * 320),
    };
    photorig_preview::encode_jpeg(&image, 80).unwrap()
}

fn app_segment(payload: &[u8]) -> Vec<u8> {
    let length = u16::try_from(payload.len() + 2).unwrap().to_be_bytes();
    [&[0xFF, 0xE1], &length[..], payload].concat()
}

fn xmp_segment(packet: &str) -> Vec<u8> {
    let namespace = b"http://ns.adobe.com/xap/1.0/\0".as_slice();
    app_segment(&[namespace, packet.as_bytes()].concat())
}

fn creator_packet() -> String {
    "<?xpacket begin=\"\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?><x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\"><rdf:Description rdf:about=\"\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\"><dc:creator><rdf:Seq><rdf:li>Alex Example</rdf:li></rdf:Seq></dc:creator></rdf:Description></rdf:RDF></x:xmpmeta>".to_owned()
}

fn file_of(half: HalfOf, shot: u8, in_camera: InCamera) -> Vec<u8> {
    let picture = picture_of(shot);
    match half {
        HalfOf::Raw => exif_of(shot, &picture, in_camera),
        HalfOf::Jpeg => {
            let exif = [
                b"Exif\0\0".to_vec(),
                exif_of(shot, &[], in_camera.without_rating()),
            ]
            .concat();
            let mut jpeg = picture[..2].to_vec();
            jpeg.extend(app_segment(&exif));
            if in_camera.captioned {
                jpeg.extend(xmp_segment(&creator_packet()));
            }
            if let Some(stars) = in_camera.rating {
                let packet = rating_packet(stars);
                jpeg.extend(xmp_segment(&packet));
            }
            jpeg.extend(&picture[2..]);
            jpeg
        }
    }
}

#[derive(Clone, Copy, Default)]
struct InCamera {
    rating: Option<u8>,
    signed: bool,
    // As a camera with an IPTC preset writes it into the XMP of its JPEG, which a raw's reader
    // does not show.
    captioned: bool,
    framed: bool,
}

impl InCamera {
    fn rating(stars: u8) -> Self {
        Self {
            rating: Some(stars),
            signed: false,
            captioned: false,
            framed: false,
        }
    }

    fn without_rating(self) -> Self {
        Self {
            rating: None,
            ..self
        }
    }
}

struct TwoCards {
    shoot: Shoot,
    first: HalfOf,
    in_camera: InCamera,
    template: Option<&'static str>,
}

impl TwoCards {
    fn landing_first(first: HalfOf) -> Self {
        Self {
            shoot: Shoot::new(),
            first,
            in_camera: InCamera::default(),
            template: None,
        }
    }

    fn card_of(&self, half: HalfOf) -> PathBuf {
        let root = self.shoot.root.path().join(half.name());
        let folder = root.join("DCIM/100NCZ_6");
        if !folder.is_dir() {
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join(half.name()), file_of(half, 1, self.in_camera)).unwrap();
        }
        root
    }

    fn landed(&self, half: HalfOf) -> PathBuf {
        crate::state::canonical(&self.shoot.destination()).join(half.name())
    }

    fn ingest_the_first(&self) -> Harness {
        let template = self.template.map(|toml| self.shoot.template(toml));
        let gate = Gate::default();
        gate.release_everything();
        let mut app = ready_to_ingest(&self.shoot, &[&self.card_of(self.first)], &gate);
        app.runtime
            .update(|state, _| state.metadata_tools.active_template_file = template);
        start_ingest(&mut app);
        wait_until_idle(&mut app);
        app.settle();
        app.wait_for_the_current_fields();
        app
    }

    fn ingest_the_second(&self, app: &mut Harness) {
        self.start_the_second(app, &Gate::default())
            .release_everything();
        self.finish_the_second(app);
    }

    fn start_the_second<'a>(&self, app: &mut Harness, gate: &'a Gate) -> &'a Gate {
        app.runtime.state.metadata.wait_for_saves();
        let card = self.card_of(self.first.other());
        let wrapper = gate.holding_each_photo();
        app.runtime.update(|state, _| {
            state.ingest.dismiss_summary();
            state.ingest.writer_wrapper_for_tests = Some(wrapper);
            state.add_card_folder(&card);
        });
        app.settle();
        start_ingest(app);
        gate
    }

    fn finish_the_second(&self, app: &mut Harness) {
        wait_until_idle(app);
        app.settle();
        app.runtime.state.metadata.wait_for_saves();
        app.settle();
    }
}

fn metadata_of(path: &Path) -> PhotoMetadata {
    read_photo_metadata(path).unwrap()
}

fn assert_shows_one_pair(app: &Harness, cards: &TwoCards) {
    assert_eq!(app.visible_names(), [RAW]);
    let index = app
        .state()
        .browsing
        .focused_index()
        .expect("a current photo");
    let record = app.state().photos.record(index).unwrap();
    assert_eq!(record.path, cards.landed(HalfOf::Raw));
    assert_eq!(record.companion, Some(cards.landed(HalfOf::Jpeg)));
    assert_eq!(app.state().photos.photo_count(), 1);
}

fn mark_and_caption(app: &mut Harness) {
    app.press(Key::Text("4".into()));
    app.press(Key::Text("t".into()));
    app.command_key('1');
    app.click("field-description");
    app.type_text("Leipzig");
    app.press(Key::Tab);
    app.runtime.state.metadata.wait_for_saves();
    app.settle();
}

fn shown_record(app: &Harness) -> &photorig_core::ImageRecord {
    let index = app
        .state()
        .browsing
        .focused_index()
        .expect("a current photo");
    app.state().photos.record(index).unwrap()
}

#[test]
fn what_was_set_on_the_first_half_shows_on_the_pair_and_is_written_to_both_files() {
    for first in [HalfOf::Raw, HalfOf::Jpeg] {
        let cards = TwoCards::landing_first(first);
        let mut app = cards.ingest_the_first();
        let photo = shown_record(&app).id;
        mark_and_caption(&mut app);
        let marked = metadata_of(&cards.landed(first));
        assert_eq!(marked.rating, Rating::new(4).unwrap());
        assert_eq!(marked.fields.description.as_deref(), Some("Leipzig"));

        cards.ingest_the_second(&mut app);

        assert_shows_one_pair(&app, &cards);
        assert_eq!(shown_record(&app).id, photo);
        assert_eq!(shown_record(&app).rating, Rating::new(4).unwrap());
        assert!(shown_record(&app).tagged);
        assert_eq!(shown_record(&app).label, marked.label);
        assert_ne!(marked.label, None::<ColorLabel>);
        for half in [HalfOf::Raw, HalfOf::Jpeg] {
            assert_eq!(metadata_of(&cards.landed(half)), marked, "{}", half.name());
        }
    }
}

#[test]
fn undoing_what_was_done_before_the_join_reaches_both_files() {
    for first in [HalfOf::Raw, HalfOf::Jpeg] {
        let cards = TwoCards::landing_first(first);
        let mut app = cards.ingest_the_first();
        app.press(Key::Text("4".into()));
        cards.ingest_the_second(&mut app);

        app.command_key('z');
        app.runtime.state.metadata.wait_for_saves();
        app.settle();

        assert_eq!(
            shown_record(&app).rating,
            Rating::default(),
            "{}",
            first.name()
        );
        for half in [HalfOf::Raw, HalfOf::Jpeg] {
            let on_disk = metadata_of(&cards.landed(half)).rating;
            assert_eq!(on_disk, Rating::default(), "{}", half.name());
        }
    }
}

#[test]
fn an_edit_after_the_join_is_written_to_both_files() {
    let cards = TwoCards::landing_first(HalfOf::Jpeg);
    let mut app = cards.ingest_the_first();
    cards.ingest_the_second(&mut app);

    app.press(Key::Text("2".into()));
    app.runtime.state.metadata.wait_for_saves();

    for half in [HalfOf::Raw, HalfOf::Jpeg] {
        let on_disk = metadata_of(&cards.landed(half)).rating;
        assert_eq!(on_disk, Rating::new(2).unwrap(), "{}", half.name());
    }
}

#[test]
fn a_crop_made_before_the_join_reaches_both_files() {
    let crop = photorig_meta::Crop {
        left: 0.1,
        top: 0.2,
        right: 0.9,
        bottom: 0.8,
        angle_degrees: 2.0,
    };
    for first in [HalfOf::Raw, HalfOf::Jpeg] {
        let cards = TwoCards::landing_first(first);
        let mut app = cards.ingest_the_first();
        app.runtime.update(|state, _| {
            state.crop_photo(state.browsing.cursor(), Some(crop));
        });

        cards.ingest_the_second(&mut app);
        app.runtime.state.metadata.wait_for_saves();

        let shown = app.state().photos.crop_of(app.state().browsing.cursor());
        assert_eq!(shown, Some(crop), "{}", first.name());
        for half in [HalfOf::Raw, HalfOf::Jpeg] {
            let written = metadata_of(&cards.landed(half)).crop;
            assert_eq!(written.stated_crop(), Some(crop), "{}", half.name());
        }
    }
}

#[test]
fn the_cameras_rating_stays_unless_the_user_set_another() {
    for first in [HalfOf::Raw, HalfOf::Jpeg] {
        for (pressed, expected) in [(None, 3), (Some("5"), 5), (Some("0"), 0)] {
            let cards = TwoCards {
                in_camera: InCamera::rating(3),
                ..TwoCards::landing_first(first)
            };
            let mut app = cards.ingest_the_first();
            if let Some(key) = pressed {
                app.press(Key::Text(key.into()));
            }

            cards.ingest_the_second(&mut app);

            let case = format!("{} first, pressed {pressed:?}", first.name());
            let expected = Rating::new(expected).unwrap();
            assert_eq!(shown_record(&app).rating, expected, "{case}");
            let companion = metadata_of(&cards.landed(HalfOf::Jpeg)).rating;
            assert_eq!(companion, expected, "{case}");
        }
    }
}

#[test]
fn joining_writes_nothing_when_only_the_camera_filled_the_files() {
    for first in [HalfOf::Raw, HalfOf::Jpeg] {
        let cards = TwoCards {
            in_camera: InCamera {
                rating: Some(0),
                signed: true,
                captioned: false,
                framed: false,
            },
            ..TwoCards::landing_first(first)
        };
        let mut app = cards.ingest_the_first();

        cards.ingest_the_second(&mut app);

        assert_shows_one_pair(&app, &cards);
        for half in [HalfOf::Raw, HalfOf::Jpeg] {
            let card_file = cards.card_of(half).join("DCIM/100NCZ_6").join(half.name());
            let landed = std::fs::read(cards.landed(half)).unwrap();
            assert_eq!(landed, std::fs::read(card_file).unwrap(), "{}", half.name());
        }
        assert!(!cards.landed(HalfOf::Raw).with_extension("xmp").exists());
    }
}

#[test]
fn what_the_camera_wrote_into_an_untouched_jpeg_is_not_written_to_the_raw() {
    let cards = TwoCards {
        in_camera: InCamera {
            captioned: true,
            ..InCamera::default()
        },
        ..TwoCards::landing_first(HalfOf::Jpeg)
    };
    let mut app = cards.ingest_the_first();
    let preset = metadata_of(&cards.landed(HalfOf::Jpeg)).fields.creator;
    assert_eq!(preset.as_deref(), Some("Alex Example"));

    cards.ingest_the_second(&mut app);

    assert_shows_one_pair(&app, &cards);
    assert!(!cards.landed(HalfOf::Raw).with_extension("xmp").exists());
}

#[test]
fn a_rating_given_to_a_jpeg_the_camera_captioned_reaches_the_raw_after_leaving_the_folder() {
    let cards = TwoCards {
        in_camera: InCamera {
            captioned: true,
            ..InCamera::default()
        },
        ..TwoCards::landing_first(HalfOf::Jpeg)
    };
    let mut app = cards.ingest_the_first();
    app.press(Key::Text("4".into()));
    app.runtime.state.metadata.wait_for_saves();
    let elsewhere = photo_folder(&[("x.jpg", "NIKON D5", "2026:12:01 10:00:00")]);
    app.runtime.update(|state, transaction| {
        state.open_folder(elsewhere.path(), transaction);
    });
    app.settle();

    cards.ingest_the_second(&mut app);

    let raw = metadata_of(&cards.landed(HalfOf::Raw));
    assert_eq!(raw.rating, Rating::new(4).unwrap());
    assert_eq!(raw.fields.creator.as_deref(), Some("Alex Example"));
}

#[test]
fn a_field_emptied_on_the_first_half_stays_empty_on_the_pair() {
    let cards = TwoCards {
        template: Some(LEIPZIG_TEMPLATE),
        ..TwoCards::landing_first(HalfOf::Jpeg)
    };
    let mut app = cards.ingest_the_first();
    app.click("field-description");
    app.command_key('a');
    app.press(Key::Backspace);
    app.press(Key::Tab);

    cards.ingest_the_second(&mut app);

    for half in [HalfOf::Raw, HalfOf::Jpeg] {
        let fields = metadata_of(&cards.landed(half)).fields;
        assert_eq!(fields.description, None, "{}", half.name());
        assert_eq!(fields.creator.as_deref(), Some("Alex Example"));
    }
}

#[test]
fn metadata_reaches_the_second_half_when_its_folder_is_not_open() {
    for first in [HalfOf::Raw, HalfOf::Jpeg] {
        let cards = TwoCards::landing_first(first);
        let mut app = cards.ingest_the_first();
        mark_and_caption(&mut app);
        let marked = metadata_of(&cards.landed(first));
        let elsewhere = photo_folder(&[("x.jpg", "NIKON D5", "2026:12:01 10:00:00")]);
        let gate = Gate::default();
        cards.start_the_second(&mut app, &gate);
        app.runtime.update(|state, transaction| {
            state.open_folder(elsewhere.path(), transaction);
        });
        app.settle();

        gate.release_everything();
        cards.finish_the_second(&mut app);

        assert_eq!(app.visible_names(), ["x.jpg"]);
        for half in [HalfOf::Raw, HalfOf::Jpeg] {
            assert_eq!(metadata_of(&cards.landed(half)), marked, "{}", half.name());
        }
        app.runtime.update(|state, transaction| {
            state.open_folder(&cards.shoot.destination(), transaction);
        });
        app.settle();
        assert_eq!(app.visible_names(), [RAW]);
    }
}

#[test]
fn a_half_that_lands_while_the_first_cards_ingest_runs_shows_one_photo_also_after_going_back() {
    let cards = TwoCards::landing_first(HalfOf::Jpeg);
    let first_card = cards.card_of(HalfOf::Jpeg);
    let held = "IMG_0002.JPG";
    std::fs::write(
        first_card.join("DCIM/100NCZ_6").join(held),
        file_of(HalfOf::Jpeg, 2, InCamera::default()),
    )
    .unwrap();
    let gate = Gate::default();
    gate.release(&[JPEG, RAW]);
    let mut app = ready_to_ingest(&cards.shoot, &[&first_card], &gate);
    start_ingest(&mut app);
    app.wait_until("the first half", |state| {
        state.browsing.order().len() == 1 && names_still_copying(state) == [held]
    });

    let second_card = cards.card_of(HalfOf::Raw);
    app.runtime
        .update(|state, _| state.add_card_folder(&second_card));
    app.settle();
    start_ingest(&mut app);
    app.wait_until("the pair", |state| {
        (state.photos.records().iter()).any(|record| record.companion.is_some())
    });
    let elsewhere = photo_folder(&[("x.jpg", "NIKON D5", "2026:12:01 10:00:00")]);
    app.runtime.update(|state, transaction| {
        state.open_folder(elsewhere.path(), transaction);
        state.open_folder(&cards.shoot.destination(), transaction);
    });
    app.settle();

    assert_eq!(app.visible_names(), [RAW]);
    assert_eq!(names_still_copying(app.state()), [held]);
    gate.release_everything();
    wait_until_idle(&mut app);
}

#[test]
fn a_save_still_running_when_the_second_half_lands_reaches_both_files() {
    for first in [HalfOf::Raw, HalfOf::Jpeg] {
        let cards = TwoCards::landing_first(first);
        let gate = Gate::default();
        gate.release_everything();
        let mut app = ready_to_ingest(&cards.shoot, &[&cards.card_of(first)], &gate);
        let slow_disk = WorkGate::default();
        app.runtime.state.metadata =
            EditedPhotos::new(SidecarStore::with_write_gate(slow_disk.clone()));
        start_ingest(&mut app);
        wait_until_idle(&mut app);
        app.wait_for_the_current_fields();
        slow_disk.hold();
        app.press(Key::Text("4".into()));

        let second = cards.card_of(first.other());
        app.runtime.update(|state, _| {
            state.ingest.dismiss_summary();
            state.add_card_folder(&second);
        });
        app.settle();
        start_ingest(&mut app);
        app.settle();
        slow_disk.release();
        wait_until_idle(&mut app);
        app.settle();
        app.runtime.state.metadata.wait_for_saves();

        for half in [HalfOf::Raw, HalfOf::Jpeg] {
            let on_disk = metadata_of(&cards.landed(half)).rating;
            assert_eq!(on_disk, Rating::new(4).unwrap(), "{}", half.name());
        }
    }
}

#[test]
fn the_app_answers_while_the_halves_are_read_and_a_rating_given_then_reaches_both() {
    for first in [HalfOf::Raw, HalfOf::Jpeg] {
        let cards = TwoCards::landing_first(first);
        let mut app = cards.ingest_the_first();
        app.runtime.state.metadata.hold_background_opens();
        let read_before = app.state().metadata.background_reads_at_the_gate();
        let gate = Gate::default();
        cards.start_the_second(&mut app, &gate);
        gate.release_everything();
        app.wait_until("the first half read", |state| {
            state.metadata.background_reads_at_the_gate() > read_before
        });

        app.press(Key::Text("4".into()));
        let rated_while_alone = shown_record(&app).companion.is_none();
        let rating_shown = shown_record(&app).rating;
        app.runtime.state.metadata.release_background_opens();
        cards.finish_the_second(&mut app);

        assert!(rated_while_alone, "{}", first.name());
        assert_eq!(rating_shown, Rating::new(4).unwrap());
        assert_shows_one_pair(&app, &cards);
        for half in [HalfOf::Raw, HalfOf::Jpeg] {
            let on_disk = metadata_of(&cards.landed(half)).rating;
            assert_eq!(on_disk, Rating::new(4).unwrap(), "{}", half.name());
        }
    }
}

#[test]
fn joining_a_photo_that_is_not_open_leaves_it_closed_and_shows_what_its_files_hold() {
    for first in [HalfOf::Raw, HalfOf::Jpeg] {
        let cards = TwoCards {
            in_camera: InCamera::rating(3),
            ..TwoCards::landing_first(first)
        };
        for half in [first, first.other()] {
            let name = half.name().replace("0001", "0002");
            let folder = cards.card_of(half).join("DCIM/100NCZ_6");
            std::fs::write(folder.join(name), file_of(half, 2, InCamera::rating(3))).unwrap();
        }
        let mut app = cards.ingest_the_first();

        cards.ingest_the_second(&mut app);

        let not_focused = app
            .state()
            .photos
            .records()
            .iter()
            .find(|record| record.path.ends_with("IMG_0002.NEF"))
            .expect("the second pair");
        assert!(!app.state().metadata.is_open(not_focused.id));
        assert!(not_focused.companion.is_some(), "{}", first.name());
        assert_eq!(not_focused.rating, Rating::new(3).unwrap());
    }
}

#[test]
fn a_rating_that_could_not_be_saved_to_the_raw_still_reaches_the_jpeg() {
    let cards = TwoCards::landing_first(HalfOf::Raw);
    let mut app = cards.ingest_the_first();
    let sidecar = cards.landed(HalfOf::Raw).with_extension("xmp");
    std::fs::create_dir(&sidecar).unwrap();
    app.press(Key::Text("4".into()));
    app.runtime.state.metadata.wait_for_saves();
    assert!(!app.state().metadata.unsaved().is_empty());

    cards.ingest_the_second(&mut app);

    assert_shows_one_pair(&app, &cards);
    assert_eq!(shown_record(&app).rating, Rating::new(4).unwrap());
    let jpeg = metadata_of(&cards.landed(HalfOf::Jpeg)).rating;
    assert_eq!(jpeg, Rating::new(4).unwrap());
    assert!(!app.state().metadata.unsaved().is_empty());
}

#[test]
fn a_caption_being_typed_while_the_second_half_lands_reaches_both_files() {
    for first in [HalfOf::Raw, HalfOf::Jpeg] {
        let cards = TwoCards::landing_first(first);
        let mut app = cards.ingest_the_first();
        let gate = Gate::default();
        cards.start_the_second(&mut app, &gate);
        app.wait_until("the placeholder", |state| !state.ingest.runs.is_empty());
        app.click("field-description");
        app.type_text("Kickoff");

        gate.release_everything();
        cards.finish_the_second(&mut app);
        app.press(Key::Tab);
        app.runtime.state.metadata.wait_for_saves();

        for half in [HalfOf::Raw, HalfOf::Jpeg] {
            let fields = metadata_of(&cards.landed(half)).fields;
            assert_eq!(
                fields.description.as_deref(),
                Some("Kickoff"),
                "{} with {} first",
                half.name(),
                first.name()
            );
        }
    }
}

#[test]
fn deleting_the_pair_takes_both_files_and_the_sidecar() {
    let cards = TwoCards::landing_first(HalfOf::Jpeg);
    let mut app = cards.ingest_the_first();
    app.press(Key::Text("4".into()));
    cards.ingest_the_second(&mut app);

    app.runtime.update(|state, transaction| {
        state.open_delete_confirmation();
        state.confirm_delete(transaction);
    });
    app.settle();

    let request = app.runtime.take_trash_requests().remove(0);
    let mut names: Vec<_> = (request.paths.iter())
        .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names, ["IMG_0001.JPG", "IMG_0001.NEF", "IMG_0001.xmp"]);
}

#[test]
fn ingesting_both_cards_again_after_the_join_copies_nothing() {
    for first in [HalfOf::Raw, HalfOf::Jpeg] {
        let cards = TwoCards::landing_first(first);
        let mut app = cards.ingest_the_first();
        mark_and_caption(&mut app);
        cards.ingest_the_second(&mut app);
        let files = || {
            let mut names: Vec<_> = std::fs::read_dir(cards.shoot.destination())
                .unwrap()
                .map(|entry| entry.unwrap().file_name())
                .collect();
            names.sort();
            names
        };
        let before = files();

        ingest_again(&mut app);

        assert_eq!(files(), before, "{}", first.name());
        assert_eq!(app.visible_names(), [RAW]);
        assert!(app.shows_text("2 already there"));
        assert!(app.shows_text("2 cards"));
    }
}

fn ingest_again(app: &mut Harness) {
    app.runtime
        .update(|state, _| state.ingest.dismiss_summary());
    app.settle();
    start_ingest(app);
    wait_until_idle(app);
    app.settle();
}

#[test]
fn copying_renaming_and_moving_the_joined_photo_take_both_files() {
    let cards = TwoCards::landing_first(HalfOf::Jpeg);
    let mut app = cards.ingest_the_first();
    app.press(Key::Text("4".into()));
    cards.ingest_the_second(&mut app);
    let (copied_to, moved_to) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let both_and_the_sidecar = |folder: &Path, stem: &str| {
        ["NEF", "JPG", "xmp"]
            .iter()
            .all(|extension| folder.join(format!("{stem}.{extension}")).is_file())
    };

    app.runtime
        .update(|state, _| state.copy_selection_to(copied_to.path()));
    app.wait_for_the_file_operation();
    assert!(both_and_the_sidecar(copied_to.path(), "IMG_0001"));

    app.runtime.update(|state, transaction| {
        state.apply(Action::RenameSelection, transaction);
    });
    app.settle();
    app.click("rename-template");
    app.command_key('a');
    app.type_text("final");
    app.press(Key::Enter);
    app.wait_for_the_file_operation();
    assert!(both_and_the_sidecar(&cards.shoot.destination(), "final"));

    app.runtime
        .update(|state, _| state.move_selection_to(moved_to.path()));
    app.wait_for_the_file_operation();
    assert!(both_and_the_sidecar(moved_to.path(), "final"));
    let left = std::fs::read_dir(cards.shoot.destination())
        .unwrap()
        .count();
    assert_eq!(left, 0);
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum AtTheJoin {
    WaitingForTheServer,
    GoingOut,
    Sent,
}

fn job_phase(app: &Harness) -> Option<UploadPhase> {
    app.state().uploads.jobs().first().map(|job| job.phase)
}

#[test]
fn a_send_made_before_the_second_half_arrived_goes_once_as_it_was_queued() {
    for first in [HalfOf::Raw, HalfOf::Jpeg] {
        for at_the_join in [
            AtTheJoin::WaitingForTheServer,
            AtTheJoin::GoingOut,
            AtTheJoin::Sent,
        ] {
            let case = format!("{} first, {at_the_join:?}", first.name());
            let account = format!("pair-{}-{at_the_join:?}", first.name());
            photorig_transfer::keychain::store_password(&account, PASSWORD).unwrap();
            let server_root = tempfile::tempdir().unwrap();
            std::fs::create_dir_all(server_root.path().join("incoming")).unwrap();
            let greeting = Arc::new(Mutex::new(()));
            let held_greeting =
                (at_the_join == AtTheJoin::GoingOut).then(|| greeting.lock().unwrap());
            let address = address_nobody_listens_on();
            let serve = || {
                ScriptedFtpServer::spawn_on(
                    address,
                    server_root.path(),
                    ServerBehavior {
                        expected_password: Some(PASSWORD.into()),
                        greeting_gate: Some(greeting.clone()),
                        ..ServerBehavior::default()
                    },
                )
            };
            let mut server = (at_the_join != AtTheJoin::WaitingForTheServer).then(serve);
            let cards = TwoCards::landing_first(first);
            let mut app = cards.ingest_the_first();
            app.runtime.update(|state, _| {
                state.send_selection(
                    keychain_destination(address, &account),
                    "agency",
                    SendOptions::default(),
                    false,
                );
            });
            let reached = match at_the_join {
                AtTheJoin::WaitingForTheServer => UploadPhase::Waiting,
                AtTheJoin::GoingOut => UploadPhase::Sending,
                AtTheJoin::Sent => UploadPhase::Succeeded,
            };
            app.wait_until(&case, |state| {
                state.uploads.jobs().first().map(|job| job.phase) == Some(reached)
            });
            let queued = std::fs::read(cards.landed(first)).unwrap();

            cards.ingest_the_second(&mut app);

            assert_shows_one_pair(&app, &cards);
            let shown = shown_record(&app).path.clone();
            let mark = app.state().uploads.marks.mark_of(&shown);
            assert!(mark.is_some(), "{case}: {:?}", job_phase(&app));
            drop(held_greeting);
            if server.is_none() {
                server = Some(serve());
                let job = app.state().uploads.jobs()[0].job;
                app.click("nav-uploads");
                app.click(&format!("job{}-retry", job.0));
            }
            app.wait_until(&case, |state| {
                state.uploads.jobs().first().map(|job| job.phase) == Some(UploadPhase::Succeeded)
            });

            assert_eq!(app.state().uploads.jobs().len(), 1, "{case}");
            let received: Vec<_> = std::fs::read_dir(server_root.path().join("incoming"))
                .unwrap()
                .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                .collect();
            assert_eq!(received, [first.name()], "{case}");
            let sent = std::fs::read(server_root.path().join("incoming").join(first.name()));
            assert_eq!(sent.unwrap(), queued, "{case}");
            assert_eq!(
                app.state().uploads.marks.mark_of(&shown),
                Some(UploadMark::Sent),
                "{case}"
            );
            drop(server);
        }
    }
}

#[test]
fn a_raw_framed_in_the_camera_shows_its_framing_whichever_half_lands_first() {
    for first in [HalfOf::Raw, HalfOf::Jpeg] {
        let mut cards = TwoCards::landing_first(first);
        cards.in_camera.framed = true;
        let mut app = cards.ingest_the_first();

        cards.ingest_the_second(&mut app);

        let shown = app.state().photos.crop_of(app.state().browsing.cursor());
        assert_eq!(shown, Some(FRAMED_IN_THE_MIDDLE), "{}", first.name());
    }
}

#[test]
fn a_half_arriving_after_a_restart_with_no_folder_open_takes_the_rating_of_the_first() {
    let cards = TwoCards::landing_first(HalfOf::Jpeg);
    let incoming = cards.card_of(HalfOf::Jpeg);
    let mut app = app_with_a_watched_folder(incoming.clone(), cards.shoot.destination());
    app.click("start-ingest");
    wait_for_the_row(&mut app, "1 ingested", None);
    app.settle();
    app.press(Key::Text("4".into()));
    app.runtime.state.metadata.wait_for_saves();
    let destination = crate::state::canonical(&cards.shoot.destination());
    app.runtime
        .update(|state, transaction| state.close_folder(&destination, transaction));
    let config = close(app);
    let raw = file_of(HalfOf::Raw, 1, cards.in_camera);
    let second_slot = incoming.join("DCIM/101NCZ_6");
    std::fs::create_dir(&second_slot).unwrap();
    std::fs::write(second_slot.join(RAW), raw).unwrap();

    let mut app = reopen(config);
    assert!(app.state().folder.members.is_empty());
    wait_for_the_row(&mut app, "1 ingested", None);
    app.runtime.state.metadata.wait_for_saves();

    let raw = metadata_of(&cards.landed(HalfOf::Raw));
    assert_eq!(raw.rating, Rating::new(4).unwrap());
}
