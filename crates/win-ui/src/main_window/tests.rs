//! The main window with pages that are made up, on a desktop that nobody sees. Its icon is only
//! told to the test.

use std::sync::mpsc;
use std::time::Instant;

use ccomem_notice::notice;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    IsWindowEnabled, VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_RETURN, VK_SPACE, VK_TAB,
};
use windows_sys::Win32::UI::Shell::{NIM_ADD, NIM_DELETE};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetWindowRect, IsWindow, PeekMessageW, BM_CLICK, PM_REMOVE, SWP_NOSIZE, SW_MINIMIZE, WM_CHAR,
    WM_NULL,
};

use super::*;
use crate::desk::{helper, on_a_desk};
use crate::pages::{
    Button, Field, FieldKind, IconState, ListRow, LogRow, Look, Mark, Page, Panel, Part, Sign,
};
use crate::place::Kind;
use crate::sheet::{height, text_of, GUARD, SETTLES};
use crate::DefaultButton;

thread_local! {
    /// The time that a test sets. Without one it is the time of Windows.
    pub(super) static TIME: Cell<Option<u64>> = const { Cell::new(None) };
}

type OnEvent = Box<dyn FnMut(&Event, &dyn Ui, &mut Vec<Page>)>;

/// Pages that are made up. What follows from an event is the closure of a test.
struct Fake {
    pages: Vec<Page>,
    heard: Rc<RefCell<Vec<Event>>>,
    then: OnEvent,
}

impl Fake {
    fn new(pages: Vec<Page>) -> Fake {
        Fake::with(pages, |_, _, _| ())
    }

    fn with(pages: Vec<Page>, then: impl FnMut(&Event, &dyn Ui, &mut Vec<Page>) + 'static) -> Fake {
        Fake {
            pages,
            heard: Rc::default(),
            then: Box::new(then),
        }
    }

    /// What was heard since the last time that this was asked.
    fn heard_now(&self) -> Vec<Event> {
        self.heard.take()
    }
}

impl Pages for Fake {
    fn names(&self) -> Vec<String> {
        (1..=self.pages.len())
            .map(|at| format!("Page {at}"))
            .collect()
    }

    fn page(&self, which: usize) -> Page {
        self.pages[which].clone()
    }

    fn icon(&self) -> IconState {
        IconState::default()
    }

    fn menu(&self) -> Vec<MenuRow> {
        vec![MenuRow::Item {
            id: 7,
            words: "Open CCOmem".to_string(),
            main: true,
        }]
    }

    fn heard(&mut self, event: Event, ui: &dyn Ui) {
        (self.then)(&event, ui, &mut self.pages);
        self.heard.borrow_mut().push(event);
    }
}

fn page(mark: &str, parts: Vec<Part>) -> Page {
    Page {
        mark: mark.to_string(),
        parts,
    }
}

fn text(look: Look, text: &str) -> Part {
    Part::Text {
        look,
        text: text.to_string(),
    }
}

fn field(id: u16, kind: FieldKind) -> Part {
    Part::Field(Field {
        id: Id::new(id),
        name: format!("Field {id}"),
        kind,
        most: 20,
        on: true,
    })
}

fn plain(text: &str) -> FieldKind {
    FieldKind::Plain {
        text: text.to_string(),
    }
}

fn tick(id: u16, ticked: bool) -> Part {
    Part::Tick {
        id: Id::new(id),
        words: format!("Box {id} & more"),
        ticked,
        on: true,
    }
}

/// A page with one of everything.
fn everything() -> Page {
    let row = |about, name: &str, ticked| ListRow {
        about,
        ticked,
        cells: vec![name.to_string(), "130".to_string()],
    };
    page(
        "one",
        vec![
            Part::Row {
                mark: Mark {
                    sign: Sign::Trouble,
                    word: "Needs you".to_string(),
                },
                look: Look::Large,
                text: "Something & nothing".to_string(),
                button: Some(Button::new(Id::new(1), "See it")),
            },
            text(Look::Dim, "What is said below it"),
            Part::Panel {
                panel: Panel::Question,
                parts: vec![
                    text(Look::Bold, "New: Alpha"),
                    Part::Link {
                        id: Id::new(2),
                        words: "See first what would be sent".to_string(),
                    },
                    Part::Buttons(vec![
                        Button::guarded(Id::about(3, 8), "Send it"),
                        Button::default(Id::about(4, 8), "Do not send it"),
                    ]),
                ],
            },
            Part::List {
                control: 5,
                heads: ["Send this character", "Level"]
                    .map(str::to_string)
                    .to_vec(),
                rows: vec![row(u64::MAX, "Bravo", true), row(9, "Charlie", false)],
            },
            tick(6, true),
            field(7, plain("Bravo")),
            field(8, FieldKind::Secret),
            Part::Log {
                id: Id::new(10),
                rows: (0..40)
                    .rev()
                    .map(|at| LogRow {
                        time: format!("22:00:{at}"),
                        text: format!("Row {at}"),
                    })
                    .collect(),
            },
        ],
    )
}

/// A window with these pages, and what Windows was told of its icon.
fn window() -> (App, Rc<RefCell<Vec<u32>>>) {
    let told: Rc<RefCell<Vec<u32>>> = Rc::default();
    let kept = Rc::clone(&told);
    let notify: Notify = Box::new(move |what, _| {
        kept.borrow_mut().push(what);
        true
    });
    let plain = Scale { dpi: 96, text: 100 };
    (App::new(notify, Some(plain)).expect("a window"), told)
}

fn opened(pages: &mut Fake) -> App {
    TIME.set(Some(50_000));
    let (app, _) = window();
    app.open_at(0, pages);
    settle(&app, pages);
    assert_eq!(pages.heard_now(), [Event::Opened]);
    app
}

/// Does all that is in the queue of this thread, as the loop does.
fn settle(app: &App, pages: &mut Fake) {
    let mut message = MSG::default();
    // SAFETY: the call writes one `MSG`.
    while unsafe { PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE) } != 0 {
        app.take(&message);
        app.work(pages);
    }
    app.work(pages);
}

/// Lets so many milliseconds go by.
fn later(by: u64) {
    TIME.set(Some(now() + by));
}

/// Lets a second go by for the guarded buttons.
fn a_second_later(app: &App, pages: &mut Fake) {
    for (by, over) in [(999, false), (1, true)] {
        later(by);
        app.inner.later(Todo::Guards);
        app.work(pages);
        assert_eq!(view(app, |view| !view.sheet.guarding()), over);
    }
}

fn view<T>(app: &App, ask: impl FnOnce(&mut View) -> T) -> T {
    let mut view = app.inner.view.borrow_mut();
    ask(view.as_mut().expect("the window has a view"))
}

/// The window of the control with these words.
fn control(app: &App, words: &str) -> HWND {
    let all = view(app, |view| view.sheet.all());
    let mut found = all.iter().filter(|(placed, _)| placed.text == words);
    found.next().unwrap_or_else(|| panic!("no {words:?}")).1
}

/// The windows of the fields and boxes, from top to bottom.
fn kinds(app: &App, wanted: fn(Kind) -> bool) -> Vec<HWND> {
    let all = view(app, |view| view.sheet.all());
    let all = all.iter().filter(|(placed, _)| wanted(placed.kind));
    all.map(|(_, window)| *window).collect()
}

fn fields(app: &App) -> Vec<HWND> {
    kinds(app, |kind| matches!(kind, Kind::Field { .. }))
}

fn focus(app: &App) -> HWND {
    focus_in(app.window)
}

fn press(app: &App, pages: &mut Fake, key: u16) {
    // SAFETY: the calls take windows and numbers.
    unsafe {
        PostMessageW(focus(app), WM_KEYDOWN, usize::from(key), 1);
        PostMessageW(focus(app), WM_KEYUP, usize::from(key), 0xc000_0001);
    }
    settle(app, pages);
}

fn click(app: &App, pages: &mut Fake, window: HWND) {
    // SAFETY: the call takes a window and numbers.
    unsafe { SendMessageW(window, BM_CLICK, 0, 0) };
    settle(app, pages);
}

fn type_into(app: &App, pages: &mut Fake, window: HWND, text: &str) {
    for unit in text.encode_utf16() {
        // SAFETY: the call takes a window and numbers.
        unsafe { SendMessageW(window, WM_CHAR, usize::from(unit), 1) };
    }
    settle(app, pages);
}

fn pressed(id: Id) -> Event {
    Event::Pressed {
        id,
        mark: "one".to_string(),
    }
}

/// Each text can be read from its control as the page has it. An `&` is an `&`.
#[test]
fn a_page_is_read_back() {
    on_a_desk(|| {
        let mut pages = Fake::new(vec![everything(), page("two", Vec::new())]);
        let app = opened(&mut pages);

        let all = view(&app, |view| view.sheet.all());
        let texts: Vec<String> = all.iter().map(|(_, window)| text_of(*window)).collect();
        for expected in [
            "!",
            "Needs you",
            "Something & nothing",
            "See it",
            "What is said below it",
            "New: Alpha",
            "<a>See first what would be sent</a>",
            "Send it",
            "Do not send it",
            // Windows reads two as one in the words of a box.
            "Box 6 && more",
            "Field 7",
            "Bravo",
        ] {
            assert!(
                texts.iter().any(|text| text == expected),
                "{expected:?} in {texts:?}"
            );
        }
        assert_eq!(text_of(app.window), "CCOmem");
        for (placed, window) in &all {
            // SAFETY: the call takes a window.
            assert_ne!(unsafe { IsWindowVisible(*window) }, 0, "{placed:?}");
        }
    });
}

/// All rows of the list are seen without scrolling in it.
#[test]
fn a_list_has_room_for_its_rows() {
    on_a_desk(|| {
        let mut pages = Fake::new(vec![everything()]);
        let app = opened(&mut pages);
        let list = kinds(&app, |kind| kind == Kind::Table)[0];
        let mut inside = RECT::default();

        // SAFETY: the call writes one `RECT`.
        unsafe { GetClientRect(list, &mut inside) };

        let bottom = table::rows_bottom(list, 2);
        assert!(bottom > 40, "{bottom}");
        assert!(bottom <= inside.bottom, "{bottom} in {}", inside.bottom);
    });
}

/// The page is drawn again with the same things on it: nothing moves, and what a person was
/// doing goes on.
#[test]
fn drawing_again_disturbs_nobody() {
    on_a_desk(|| {
        let mut pages = Fake::new(vec![everything()]);
        let app = opened(&mut pages);
        let name = fields(&app)[0];
        give_focus(app.window, name);
        type_into(&app, &mut pages, name, "x & y ");
        // SAFETY: the calls take a window and numbers.
        unsafe {
            use windows_sys::Win32::UI::Controls::EM_SETSEL;
            SendMessageW(name, EM_SETSEL, 2, 3);
        }
        view(&app, |view| view.sheet.scroll(Scroll::To(30)));
        let all = |app: &App| -> Vec<HWND> {
            let all = view(app, |view| view.sheet.all());
            all.into_iter().map(|(_, window)| window).collect()
        };
        let before = all(&app);
        pages.heard_now();

        // One text changes, and the page says another start of the field, which is not taken.
        pages.pages[0].parts[1] = text(Look::Dim, "Time left: 4:30");
        pages.pages[0].parts[5] = field(7, plain("Charlie"));
        app.inner.later(Todo::Woken);
        app.work(&mut pages);

        assert_eq!(all(&app), before, "every control is the one from before");
        assert_eq!(focus(&app), name);
        assert_eq!(text_of(name), "x & y Bravo");
        let mut marked = [0u32; 2];
        // SAFETY: with this message the control writes two numbers.
        unsafe {
            use windows_sys::Win32::UI::Controls::EM_GETSEL;
            let [from, to] = &mut marked;
            let (from, to) = (&raw mut *from, &raw mut *to);
            SendMessageW(name, EM_GETSEL, from.addr(), to.addr() as isize);
        }
        assert_eq!(marked, [2, 3]);
        assert_eq!(view(&app, |view| view.sheet.scrolled_to().0), 30);
        assert!(!control(&app, "Time left: 4:30").is_null());
        assert_eq!(pages.heard_now(), [Event::Woken]);
    });
}

/// A new row comes above while a person reads further down in the log: the lines that they
/// read stay where they are.
#[test]
fn a_log_stays_where_it_is_read() {
    on_a_desk(|| {
        use windows_sys::Win32::UI::Controls::{EM_GETFIRSTVISIBLELINE, EM_LINESCROLL};

        let mut pages = Fake::new(vec![everything()]);
        let app = opened(&mut pages);
        let log = kinds(&app, |kind| matches!(kind, Kind::Long { .. }))[0];
        // SAFETY: the calls take a window and numbers.
        let first = || unsafe { SendMessageW(log, EM_GETFIRSTVISIBLELINE, 0, 0) };
        let add = |pages: &mut Fake, name: &str| {
            let Some(Part::Log { rows, .. }) = pages.pages[0].parts.last_mut() else {
                panic!("the log is the last part");
            };
            let row = LogRow {
                time: "23:00:00".to_string(),
                text: name.to_string(),
            };
            rows.insert(0, row);
            rows.pop();
            app.inner.later(Todo::Woken);
            app.work(pages);
        };

        add(&mut pages, "First");
        assert_eq!(first(), 0, "who reads the top goes on seeing the newest");
        // SAFETY: as above.
        unsafe { SendMessageW(log, EM_LINESCROLL, 0, 5) };
        assert_eq!(first(), 5);
        add(&mut pages, "Second");

        assert_eq!(first(), 6);
        assert!(text_of(log).starts_with("23:00:00\tSecond\r\n23:00:00\tFirst\r\n22:00:39"));
    });
}

/// The X hides the window and nothing else. What was typed stays, but for a secret.
#[test]
fn the_x_hides_it_and_forgets_the_secret() {
    on_a_desk(|| {
        let mut pages = Fake::new(vec![everything()]);
        let app = opened(&mut pages);
        let [name, key] = fields(&app)[..] else {
            panic!("two fields");
        };
        type_into(&app, &mut pages, name, "a");
        type_into(&app, &mut pages, key, "pa55");
        let typed = |id| Event::Typed(Id::new(id));
        let mut expected = vec![typed(7)];
        expected.extend([const { Event::Typed(Id::new(8)) }; 4]);
        assert_eq!(pages.heard_now(), expected);
        assert_eq!(Ui::typed(&app, Id::new(8)), "pa55");

        // SAFETY: the call takes a window and numbers.
        unsafe { PostMessageW(app.window, WM_CLOSE, 0, 0) };
        settle(&app, &mut pages);

        // SAFETY: the calls take a window.
        unsafe {
            assert_eq!(IsWindowVisible(app.window), 0);
            assert_ne!(IsWindow(app.window), 0);
        }
        assert_eq!(pages.heard_now(), [Event::Closed]);
        assert_eq!(Ui::typed(&app, Id::new(8)), "");
        assert_eq!(Ui::typed(&app, Id::new(7)), "aBravo");

        app.inner.later(Todo::Icon(IconEvent::Open));
        settle(&app, &mut pages);
        // SAFETY: as above.
        unsafe { assert_ne!(IsWindowVisible(app.window), 0) };
        assert_eq!(pages.heard_now(), [Event::Opened]);
        assert_eq!(text_of(name), "aBravo");
    });
}

/// A secret is known to the field alone: no event and nothing that can be printed has it. On
/// the way to another page it is gone, and what was typed beside it is not.
#[test]
fn a_secret_stays_in_its_field() {
    on_a_desk(|| {
        let mut pages = Fake::new(vec![everything(), page("two", vec![tick(20, false)])]);
        let app = opened(&mut pages);
        let [name, key] = fields(&app)[..] else {
            panic!("two fields");
        };
        type_into(&app, &mut pages, name, "a");
        type_into(&app, &mut pages, key, "pa55");
        let all = view(&app, |view| view.sheet.all());
        assert!(!format!("{all:?}{:?}", pages.heard_now()).contains("pa55"));
        assert!(!all.iter().any(|(placed, _)| placed.text.contains("pa55")));

        view(&app, |view| view.focus_list());
        press(&app, &mut pages, VK_DOWN);
        assert_eq!(pages.heard_now(), [Event::Page(1)]);
        assert!(fields(&app).is_empty());
        app.go_to(0);
        app.work(&mut pages);

        assert!(
            pages.heard_now().is_empty(),
            "the program went there itself"
        );
        assert_eq!(Ui::typed(&app, Id::new(7)), "aBravo");
        assert_eq!(Ui::typed(&app, Id::new(8)), "");
    });
}

/// A text that the program puts into a field is there, and nobody hears of it as typed.
#[test]
fn a_program_can_fill_a_field() {
    on_a_desk(|| {
        let mut pages = Fake::with(vec![everything()], |event, ui, _| {
            if *event == Event::Typed(Id::new(7)) {
                ui.put(Id::new(7), "http://example.com");
                ui.put(Id::new(8), "moved");
            }
        });
        let app = opened(&mut pages);
        let [name, key] = fields(&app)[..] else {
            panic!("two fields");
        };

        type_into(&app, &mut pages, name, "a");

        assert_eq!(text_of(name), "http://example.com");
        assert_eq!(text_of(key), "moved");
        assert_eq!(pages.heard_now(), [Event::Typed(Id::new(7))]);
    });
}

/// Tab goes from the list of the pages through everything on the page, from top to bottom.
/// Escape does nothing.
#[test]
fn the_keyboard_reaches_everything() {
    on_a_desk(|| {
        let mut pages = Fake::new(vec![everything()]);
        let app = opened(&mut pages);
        a_second_later(&app, &mut pages);
        view(&app, |view| view.focus_list());
        let start = focus(&app);
        let mut order = Vec::new();
        for _ in 0..30 {
            press(&app, &mut pages, VK_TAB);
            if focus(&app) == start {
                break;
            }
            let at = focus(&app);
            let id = view(&app, |view| view.sheet.placed_of(at).map(|one| one.id));
            order.push(view(&app, |view| view.id_of(id.expect("on the page"))));
        }

        let expected = [
            Id::new(1),
            Id::new(2),
            Id::about(3, 8),
            Id::about(4, 8),
            Id::new(5),
            Id::new(6),
            Id::new(7),
            Id::new(8),
            Id::new(10),
        ];
        assert_eq!(order, expected.map(Some));
        press(&app, &mut pages, VK_ESCAPE);
        // SAFETY: the call takes a window.
        unsafe { assert_ne!(IsWindowVisible(app.window), 0) };
        assert!(pages.heard_now().is_empty());
    });
}

/// Enter presses the button it is at. Everywhere else it presses the page's own button, which
/// never is one that says yes to a question.
#[test]
fn enter_presses_what_it_should() {
    on_a_desk(|| {
        let mut pages = Fake::new(vec![everything()]);
        let app = opened(&mut pages);

        press(&app, &mut pages, VK_RETURN);
        assert_eq!(pages.heard_now(), [pressed(Id::about(4, 8))]);
        give_focus(app.window, fields(&app)[0]);
        press(&app, &mut pages, VK_RETURN);
        assert_eq!(pages.heard_now(), [pressed(Id::about(4, 8))]);
        for (words, id) in [("See it", 1), ("See first what would be sent", 2)] {
            give_focus(app.window, control(&app, words));
            press(&app, &mut pages, VK_RETURN);
            assert_eq!(pages.heard_now(), [pressed(Id::new(id))]);
        }
    });
}

/// A button that says yes takes nothing in its first second: not when it comes onto the
/// screen, not when its question changed, and not when the window comes to the front.
#[test]
fn a_guarded_button_waits() {
    on_a_desk(|| {
        let mut pages = Fake::new(vec![everything()]);
        let app = opened(&mut pages);
        let yes = control(&app, "Send it");
        let id = Id::about(3, 8);
        let waits = |app: &App, pages: &mut Fake| {
            click(app, pages, yes);
            give_focus(app.window, yes);
            press(app, pages, VK_SPACE);
            let heard = pages.heard_now();
            assert!(!heard.contains(&pressed(id)), "{heard:?}");
            a_second_later(app, pages);
            click(app, pages, yes);
            assert_eq!(pages.heard_now(), [pressed(id)]);
        };

        waits(&app, &mut pages);
        // Another program was in front, and this window comes back.
        // SAFETY: the call takes a window and numbers.
        unsafe { SendMessageW(app.window, WM_ACTIVATE, 1, 0) };
        waits(&app, &mut pages);
        // The same button stands for another character now, as another one.
        let Some(Part::Panel { parts, .. }) = pages.pages[0].parts.get_mut(2) else {
            panic!("the question is the third part");
        };
        parts[0] = text(Look::Bold, "New: Delta");
        app.inner.later(Todo::Woken);
        app.work(&mut pages);
        pages.heard_now();
        waits(&app, &mut pages);
    });
}

/// Nobody who uses only the keyboard is left standing when the button under it goes away or
/// takes nothing for a second, and they never stand on a yes by that.
#[test]
fn the_keyboard_is_never_lost() {
    on_a_desk(|| {
        let mut pages = Fake::new(vec![everything(), page("two", Vec::new())]);
        let app = opened(&mut pages);
        a_second_later(&app, &mut pages);
        let yes = control(&app, "Send it");
        give_focus(app.window, yes);
        app.inner.with_view(|view| view.sheet.begin_guards(now()));
        assert_eq!(focus(&app), control(&app, "See it"));
        a_second_later(&app, &mut pages);
        assert_eq!(focus(&app), yes, "it comes back");

        pages.pages[0].parts.remove(2);
        app.inner.later(Todo::Woken);
        app.work(&mut pages);
        assert_eq!(focus(&app), control(&app, "See it"));

        pages.pages[0].parts = vec![text(Look::Plain, "Nothing to press")];
        app.inner.later(Todo::Woken);
        app.work(&mut pages);
        assert_eq!(Some(focus(&app)), list_of(&app));
    });
}

fn list_of(app: &App) -> Option<HWND> {
    view(app, |view| {
        view.focus_list();
        Some(focus_in(app.window))
    })
}

/// A box shows what the page says. When the program does not take the tick, it is gone again.
#[test]
fn a_box_shows_what_the_page_says() {
    on_a_desk(|| {
        let takes = Rc::new(Cell::new(false));
        let asked = Rc::clone(&takes);
        let mut pages = Fake::with(vec![everything()], move |event, _, pages| {
            if let (Event::Ticked { id, on, .. }, true) = (event, asked.get()) {
                if *id == Id::new(6) {
                    pages[0].parts[4] = tick(6, *on);
                }
            }
        });
        let app = opened(&mut pages);
        let box_6 = control(&app, "Box 6 & more");
        let id = view(&app, |view| view.sheet.placed_of(box_6).map(|one| one.id));
        let ticked = |app: &App| view(app, |view| view.sheet.ticked(id.expect("a box")));
        let event = Event::Ticked {
            id: Id::new(6),
            on: false,
            mark: "one".to_string(),
        };

        click(&app, &mut pages, box_6);
        assert_eq!(pages.heard_now(), std::slice::from_ref(&event));
        assert!(ticked(&app), "the program did not take it");
        takes.set(true);
        click(&app, &mut pages, box_6);
        assert_eq!(pages.heard_now(), [event]);
        assert!(!ticked(&app));
    });
}

/// The same for the boxes of a list. A row is known by whom it is about, wherever it stands.
#[test]
fn a_row_is_known_by_whom_it_is_about() {
    on_a_desk(|| {
        let mut pages = Fake::new(vec![everything()]);
        let app = opened(&mut pages);
        let list = kinds(&app, |kind| kind == Kind::Table)[0];
        give_focus(app.window, list);
        let ticked = |about, on| Event::Ticked {
            id: Id::about(5, about),
            on,
            mark: "one".to_string(),
        };

        press(&app, &mut pages, VK_SPACE);
        assert_eq!(pages.heard_now(), [ticked(u64::MAX, false)]);
        assert!(table::ticked(list, 0), "the page says so still");

        // A new row comes above. The keyboard stays with the row that it was at.
        let Some(Part::List { rows, .. }) = pages.pages[0].parts.get_mut(3) else {
            panic!("the list is the fourth part");
        };
        let new = ListRow {
            about: 4,
            ticked: false,
            cells: vec!["Alpha".to_string(), "1".to_string()],
        };
        rows.insert(0, new);
        app.inner.later(Todo::Woken);
        app.work(&mut pages);
        pages.heard_now();
        assert_eq!(table::selected(list), Some(1));
        // Another row stands now where a click would have met this one.
        press(&app, &mut pages, VK_SPACE);
        assert_eq!(pages.heard_now(), []);
        later(SETTLES);
        press(&app, &mut pages, VK_SPACE);
        assert_eq!(pages.heard_now(), [ticked(u64::MAX, false)]);
        let boxes = [0, 1, 2].map(|row| table::ticked(list, row));
        assert_eq!(boxes, [false, true, false]);
    });
}

/// Who cannot see the page hears of each row what stands first in it.
#[test]
fn a_row_has_the_name_of_whom_it_is_about() {
    on_a_desk(|| {
        let mut pages = Fake::new(vec![everything()]);
        let app = opened(&mut pages);
        let list = kinds(&app, |kind| kind == Kind::Table)[0];
        let names = [0, 1].map(|row| table::name_of(list, row));
        assert_eq!(names, ["Bravo", "Charlie"]);
    });
}

/// A long list does not fit, and the page follows the keyboard from row to row.
#[test]
fn the_row_at_the_keyboard_is_in_sight() {
    on_a_desk(|| {
        let rows = |count: u64| {
            let row = |about| ListRow {
                about,
                ticked: false,
                cells: vec![format!("Name {about}"), "1".to_string()],
            };
            Part::List {
                control: 5,
                heads: ["Send this character", "Level"]
                    .map(str::to_string)
                    .to_vec(),
                rows: (1..=count).map(row).collect(),
            }
        };
        let parts = vec![tick(8, true), rows(40), tick(9, true)];
        let mut pages = Fake::new(vec![page("one", parts)]);
        let app = opened(&mut pages);
        let list = kinds(&app, |kind| kind == Kind::Table)[0];
        give_focus(app.window, list);
        let seen = |app: &App| {
            view(app, |view| {
                let (row, top, tall) = table::focused_row(list).expect("a row");
                let y = view.sheet.placed_of(list).expect("the list").place.y + top;
                let (from, _) = view.sheet.scrolled_to();
                let room = height(view.sheet.window());
                assert!(from <= y && y + tall <= from + room, "row {row}");
                row
            })
        };
        for row in 1..40 {
            press(&app, &mut pages, VK_DOWN);
            assert_eq!(seen(&app), row);
        }
        press(&app, &mut pages, VK_HOME);
        assert_eq!(seen(&app), 0);
        // The head of the list comes with the first row.
        let (from, _) = view(&app, |view| view.sheet.scrolled_to());
        let y = view(&app, |view| view.sheet.placed_of(list).unwrap().place.y);
        assert!(from <= y);
        press(&app, &mut pages, VK_END);
        assert_eq!(seen(&app), 39);
    });
}

/// What a key does may take something away above the control that it was for.
#[test]
fn the_control_of_a_key_stays_in_sight() {
    on_a_desk(|| {
        let lines = |from: usize, to: usize| {
            let line = |at| text(Look::Plain, &format!("Line {at}"));
            (from..to).map(line).collect::<Vec<Part>>()
        };
        let whole = move |from| {
            let parts = [lines(from, 60), vec![tick(8, true)], lines(60, 120)];
            page("one", parts.concat())
        };
        let mut pages = Fake::with(vec![whole(0)], move |event, _, pages| {
            if matches!(event, Event::Ticked { .. }) {
                pages[0] = whole(20);
            }
        });
        let app = opened(&mut pages);
        let eight = control(&app, "Box 8 & more");
        give_focus(app.window, eight);
        view(&app, |view| view.sheet.bring_into_sight(eight));
        later(SETTLES);
        let in_sight = |app: &App| {
            view(app, |view| {
                let place = view.sheet.placed_of(eight).expect("the box").place;
                let (from, _) = view.sheet.scrolled_to();
                let room = height(view.sheet.window());
                from <= place.y && place.y + place.h <= from + room
            })
        };
        assert!(in_sight(&app));
        press(&app, &mut pages, VK_SPACE);
        assert!(matches!(pages.heard_now()[..], [Event::Ticked { .. }]));
        assert!(in_sight(&app));
    });
}

/// All that would be sent of one character can be longer than a control may be when it is made.
#[test]
fn a_long_text_is_all_there() {
    on_a_desk(|| {
        let long = "A line of it.\n".repeat(10_000);
        let sheet = Part::Sheet {
            id: Id::new(3),
            text: long.clone(),
        };
        let mut pages = Fake::new(vec![page("one", vec![sheet])]);
        let app = opened(&mut pages);
        let field = kinds(&app, |kind| matches!(kind, Kind::Long { .. }))[0];
        assert_eq!(text_of(field).replace("\r\n", "\n"), long);
    });
}

/// The screen that the window stood on was taken away while it was closed to its icon.
#[test]
fn a_window_on_no_screen_comes_back() {
    on_a_desk(|| {
        let mut pages = Fake::new(vec![everything()]);
        let app = opened(&mut pages);
        let on_a_screen = || {
            // SAFETY: the call takes the window and a number.
            !unsafe { MonitorFromWindow(app.window, MONITOR_DEFAULTTONULL) }.is_null()
        };
        // SAFETY: the calls take the window and numbers.
        unsafe {
            ShowWindow(app.window, SW_HIDE);
            let how = SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
            SetWindowPos(app.window, null_mut(), -20_000, -20_000, 0, 0, how);
        }
        assert!(!on_a_screen());
        app.inner.later(Todo::Open);
        app.work(&mut pages);
        assert!(on_a_screen());
    });
}

/// Nobody sees the page of a window that was made small, so nobody asks for it.
#[test]
fn a_small_window_asks_for_nothing() {
    on_a_desk(|| {
        let mut pages = Fake::new(vec![everything()]);
        let app = opened(&mut pages);
        let asks = || {
            // SAFETY: the message carries numbers.
            unsafe { SendMessageW(app.window, WM_TIMER, SECOND, 0) };
            app.inner.todo.take().contains(&Todo::Again)
        };
        assert!(asks());
        for (how, asked) in [(SW_MINIMIZE, false), (SW_RESTORE, true)] {
            // SAFETY: the call takes the window and a number.
            unsafe { ShowWindow(app.window, how) };
            app.inner.todo.take();
            assert_eq!(asks(), asked);
        }
    });
}

/// The first click of a double click answers the question, and what stands below it moves up.
/// The second one is not meant for that.
#[test]
fn what_has_just_moved_takes_no_click() {
    on_a_desk(|| {
        let mut pages = Fake::with(vec![everything()], |event, _, pages| {
            if matches!(event, Event::Pressed { id, .. } if *id == Id::about(4, 8)) {
                pages[0].parts.remove(2);
            }
        });
        let app = opened(&mut pages);
        let no = control(&app, "Do not send it");
        let (box_6, list) = (
            control(&app, "Box 6 & more"),
            kinds(&app, |kind| kind == Kind::Table)[0],
        );
        let ticked = |id, on| Event::Ticked {
            id,
            on,
            mark: "one".to_string(),
        };
        click(&app, &mut pages, no);
        assert_eq!(pages.heard_now(), [pressed(Id::about(4, 8))]);

        give_focus(app.window, list);
        for (by, heard) in [
            (0, vec![]),
            (SETTLES - 1, vec![]),
            (
                1,
                vec![
                    ticked(Id::new(6), false),
                    ticked(Id::about(5, u64::MAX), false),
                ],
            ),
        ] {
            later(by);
            click(&app, &mut pages, box_6);
            give_focus(app.window, list);
            press(&app, &mut pages, VK_SPACE);
            assert_eq!(pages.heard_now(), heard, "{by}");
            // Nobody took it, so the boxes stand as before.
            let id = view(&app, |view| view.sheet.placed_of(box_6).unwrap().id);
            assert!(view(&app, |view| view.sheet.ticked(id)) && table::ticked(list, 0));
        }
        // What allows something waits longer.
        press(&app, &mut pages, VK_DOWN);
        for (by, heard) in [
            (GUARD - SETTLES - 1, vec![]),
            (1, vec![ticked(Id::about(5, 9), true)]),
        ] {
            later(by);
            press(&app, &mut pages, VK_SPACE);
            assert_eq!(pages.heard_now(), heard, "{by}");
        }
    });
}

/// A key that is pressed twice does nothing to the control that got the keyboard in between.
#[test]
fn a_second_key_is_not_for_the_next_one() {
    on_a_desk(|| {
        let mut pages = Fake::with(vec![everything()], |event, _, pages| {
            if matches!(event, Event::Pressed { id, .. } if *id == Id::about(3, 8)) {
                pages[0].parts.remove(2);
            }
        });
        let app = opened(&mut pages);
        a_second_later(&app, &mut pages);
        let (yes, see) = (control(&app, "Send it"), control(&app, "See it"));
        give_focus(app.window, yes);
        press(&app, &mut pages, VK_SPACE);
        assert_eq!(pages.heard_now(), [pressed(Id::about(3, 8))]);
        assert_eq!(focus(&app), see);
        press(&app, &mut pages, VK_SPACE);
        assert_eq!(pages.heard_now(), []);
        later(SETTLES);
        press(&app, &mut pages, VK_SPACE);
        assert_eq!(pages.heard_now(), [pressed(Id::new(1))]);
    });
}

/// The same on a page that a button turned to. Whoever chose the page in the list had the mouse
/// there, and need not wait.
#[test]
fn a_page_turned_to_takes_no_click_at_once() {
    on_a_desk(|| {
        let pages = vec![everything(), page("one", vec![tick(6, true)])];
        let mut pages = Fake::with(pages, |event, ui, _| {
            if matches!(event, Event::Pressed { id, .. } if *id == Id::new(1)) {
                ui.go_to(1);
            }
        });
        let app = opened(&mut pages);
        click(&app, &mut pages, control(&app, "See it"));
        pages.heard_now();
        let unticked = Event::Ticked {
            id: Id::new(6),
            on: false,
            mark: "one".to_string(),
        };
        click(&app, &mut pages, control(&app, "Box 6 & more"));
        assert_eq!(pages.heard_now(), []);
        for which in [0, 1] {
            app.inner.later(Todo::Page(which));
            settle(&app, &mut pages);
            click(&app, &mut pages, control(&app, "Box 6 & more"));
            assert_eq!(pages.heard_now(), [Event::Page(which), unticked.clone()]);
        }
    });
}

/// A message that Windows held back is shown by the clock of the window, as soon as Windows
/// takes one again.
#[test]
fn a_message_that_is_owed_comes_by_itself() {
    use crate::tray::tests::TAKES;
    use windows_sys::Win32::UI::Shell::NIM_MODIFY;

    on_a_desk(|| {
        let (app, told) = window();
        let given = || {
            told.borrow()
                .iter()
                .filter(|what| **what == NIM_MODIFY)
                .count()
        };
        // SAFETY: the call takes a window and numbers.
        let clock = || unsafe { SendMessageW(app.window, WM_TIMER, OWED, 0) };
        app.inner.tray.get().expect("an icon").add();
        for (over, comes) in [(false, 2), (true, 1)] {
            TAKES.set(Some(false));
            let before = given();
            app.message("A title", "a text");
            clock();
            if over {
                app.message_over();
            }
            TAKES.set(Some(true));
            clock();
            clock();
            assert_eq!(given() - before, comes);
        }
    });
}

/// The window takes another scale: everything grows, and the field keeps its text and the
/// keyboard.
#[test]
fn another_scaling_keeps_what_was_done() {
    on_a_desk(|| {
        let mut pages = Fake::new(vec![everything()]);
        let app = opened(&mut pages);
        let name = fields(&app)[0];
        give_focus(app.window, name);
        type_into(&app, &mut pages, name, "a");
        let tall = |window| {
            let mut place = RECT::default();
            // SAFETY: the call writes one `RECT`.
            unsafe { GetWindowRect(window, &mut place) };
            place.bottom - place.top
        };
        let before = tall(name);

        let larger = Scale {
            dpi: 192,
            text: 100,
        };
        app.inner.with_view(|view| view.renew(larger, now()));
        settle(&app, &mut pages);

        assert!(tall(name) > before * 3 / 2);
        assert_eq!(focus(&app), name);
        assert_eq!(text_of(name), "aBravo");
    });
}

/// Starts the window with its own loop in a thread, and gives what came of `act`, which is
/// done by another thread with the way to the window.
fn while_it_runs(
    pages: impl FnOnce() -> Fake + Send + 'static,
    open: bool,
    act: impl FnOnce(Wake) + Send + 'static,
) -> (Duration, Vec<Event>, Vec<u32>) {
    on_a_desk(move || {
        let (way, wait) = mpsc::channel();
        let other = helper(move || {
            let wake = wait.recv().expect("the window is there");
            act(wake);
            let ended = Instant::now();
            wake.end();
            ended
        });
        let (app, told) = window();
        let mut pages = pages();
        way.send(app.wake()).expect("somebody waits");
        app.run(open, &mut pages);
        let ended = Instant::now();
        // SAFETY: the call takes a window.
        unsafe { assert!(!open || IsWindowVisible(app.window) != 0) };
        drop(app);
        let asked = other.join().expect("it went well");
        let told = told.borrow().clone();
        (ended.duration_since(asked), pages.heard_now(), told)
    })
}

/// Waits until a window stands in front of the main one.
fn until_in_front(wake: Wake) {
    let window = without_provenance_mut(wake.window());
    for _ in 0..1000 {
        if let Some(front) = in_front(window).first() {
            // It is there when it answers.
            //
            // SAFETY: the call takes a window and numbers.
            unsafe { SendMessageW(*front, WM_NULL, 0, 0) };
            return;
        }
        sleep(Duration::from_millis(20));
    }
    panic!("no window came");
}

/// How long the end may take.
const SOON: Duration = Duration::from_secs(1);

/// Another thread wakes the window and ends it. The icon is added at the start and goes at the
/// end, and the window is never shown when it is not asked for.
#[test]
fn another_thread_wakes_it_and_ends_it() {
    let pages = || Fake::new(vec![everything()]);
    let (took, heard, told) = while_it_runs(pages, false, |wake| {
        let window: HWND = without_provenance_mut(wake.window());
        sleep(Duration::from_millis(300));
        // SAFETY: the call takes a window.
        unsafe { assert_eq!(IsWindowVisible(window), 0) };
        wake.redraw();
        sleep(Duration::from_millis(300));
    });

    assert!(took < SOON, "{took:?}");
    assert_eq!(heard, [Event::Woken]);
    assert_eq!(told.first(), Some(&NIM_ADD));
    assert_eq!(told.last(), Some(&NIM_DELETE));
}

/// It also ends at once while a question, the notice or the menu of the icon stands
/// open. None of them is answered with a yes by that.
#[test]
fn it_ends_also_while_something_waits() {
    let asks = || {
        Fake::with(vec![everything()], |event, ui, pages| {
            if *event == Event::Woken {
                let question = Message {
                    title: "CCOmem",
                    main: "Unlink this PC?",
                    text: "What the site has stays there.",
                    yes: "Unlink this PC",
                    no: Some("Cancel"),
                    box_text: None,
                    default: DefaultButton::No,
                };
                let answer = ui.ask(&question).expect("a question");
                pages[0].mark = format!("{}", answer.yes);
                // After the end nobody is asked any more.
                assert_eq!(ui.ask(&question).map(|answer| answer.yes), Ok(false));
            }
        })
    };
    let (took, heard, _) = while_it_runs(asks, true, |wake| {
        wake.redraw();
        until_in_front(wake);
        let window: HWND = without_provenance_mut(wake.window());
        // SAFETY: the call takes a window.
        unsafe { assert_eq!(IsWindowEnabled(window), 0, "the window behind it waits") };
    });
    assert!(took < SOON, "{took:?}");
    assert_eq!(heard, [Event::Opened, Event::Woken]);

    let shows = || {
        Fake::with(vec![everything()], |event, ui, _| {
            if *event == Event::Woken {
                let notice = notice("example.com").expect("a good name");
                let answer = ui.notice(&notice, true, true).expect("a notice");
                assert!(!answer.agreed);
            }
        })
    };
    let (took, _, _) = while_it_runs(shows, false, |wake| {
        wake.redraw();
        until_in_front(wake);
    });
    assert!(took < SOON, "{took:?}");

    let pages = || Fake::new(vec![everything()]);
    let (took, heard, _) = while_it_runs(pages, false, |wake| {
        let window = without_provenance_mut(wake.window());
        // SAFETY: the call takes a window and numbers, as the taskbar sends them.
        unsafe { PostMessageW(window, messages().icon, 0, (1 << 16) | 0x7b) };
        sleep(Duration::from_millis(500));
    });
    assert!(took < SOON, "{took:?}");
    assert!(
        heard.is_empty(),
        "nothing of the menu was chosen: {heard:?}"
    );
}

/// A second start finds the window and opens it. Without one it says so.
#[test]
fn a_second_start_opens_the_window() {
    assert!(!on_a_desk(|| ask_to_open(CLASS)));

    let pages = || Fake::new(vec![everything()]);
    let (_, heard, _) = while_it_runs(pages, true, |wake| {
        let window: HWND = without_provenance_mut(wake.window());
        sleep(Duration::from_millis(300));
        // SAFETY: the calls take a window and numbers.
        unsafe { PostMessageW(window, WM_CLOSE, 0, 0) };
        sleep(Duration::from_millis(300));
        assert_eq!(bring_to_front(), Front::Shown);
        sleep(Duration::from_millis(300));
    });

    assert_eq!(heard, [Event::Opened, Event::Closed, Event::Opened]);
}

/// Windows may end, and the icon is gone then.
#[test]
fn windows_may_end() {
    on_a_desk(|| {
        let (app, told) = window();
        let mut pages = Fake::new(vec![everything()]);
        app.work(&mut pages);
        app.inner.tray.get().expect("an icon").add();

        // SAFETY: the calls take a window and numbers.
        unsafe {
            assert_eq!(SendMessageW(app.window, WM_QUERYENDSESSION, 0, 0), 1);
            assert!(app.work(&mut pages), "the question alone ends nothing");
            SendMessageW(app.window, WM_ENDSESSION, 1, 0);
        }

        assert_eq!(told.borrow().last(), Some(&NIM_DELETE));
        assert!(!app.work(&mut pages));
    });
}

#[test]
fn nobody_is_woken_without_a_window() {
    let wake = Wake::nobody();
    wake.redraw();
    wake.end();
    assert_eq!(wake.window(), 0);
}

/// The other threads of the program are given one.
#[test]
fn the_way_goes_to_any_thread() {
    fn any_thread<T: Send + Sync + Copy + 'static>(_: T) {}
    any_thread(Wake::nobody());
}

/// Where Windows begins with a new taskbar, the icon is added to it.
#[test]
fn the_icon_comes_back_with_a_new_taskbar() {
    on_a_desk(|| {
        let (app, told) = window();
        app.inner.tray.get().expect("an icon").add();
        told.take();

        // SAFETY: the call takes a window and numbers.
        unsafe { SendMessageW(app.window, messages().taskbar, 0, 0) };

        assert!(told.borrow().contains(&NIM_ADD));
    });
}
