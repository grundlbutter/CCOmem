//! Where everything of the notice stands in its window.
//!
//! The text stands above on a page that scrolls when it is too high for the screen. Below it
//! stands a part that never scrolls: always with the two buttons, and as long as there is
//! room, with the box as well. On a small screen with large letters the box stands at the end
//! of the text instead.

#![forbid(unsafe_code)]

use crate::face::{Face, Measure, Scale, Size};
use crate::layout::Layout;
use crate::place::{Ground, Ink, Kind, Place, Placed, Placer, BUTTON_GAP};

/// The number of the box.
pub(crate) const BOX: u16 = 101;

/// The width of the window, in units, as long as the screen has room for it. Lines of the
/// text then hold about 100 characters.
const WIDTH: i32 = 640;

/// The room at both sides, in units.
const SIDE: i32 = 20;
/// The room between two paragraphs.
const BETWEEN: i32 = 8;

/// The notice in its window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Places {
    /// The inside of the window.
    pub(crate) size: Size,
    /// What stands on the page that scrolls.
    pub(crate) page: Vec<Placed>,
    /// How high that page is.
    pub(crate) tall: i32,
    /// What stands below it. Its rows are counted from its own top.
    pub(crate) below: Vec<Placed>,
    /// How high the lower part is.
    pub(crate) below_tall: i32,
}

/// Works out the window. `room` is the largest inside that fits on the screen, and `bar` the
/// width of a scroll bar there.
pub(crate) fn places(
    layout: &Layout,
    measure: Measure<'_>,
    scale: Scale,
    room: Size,
    bar: i32,
) -> Places {
    let w = scale.with_text(WIDTH).min(room.w);
    let mut below = lower_part(layout, measure, scale, w, true);
    let mut tight = false;
    // The text keeps at least half of the screen.
    if below.1 > room.h / 2 {
        below = lower_part(layout, measure, scale, w, false);
        tight = true;
    }
    let (page, tall) = upper_part(layout, measure, scale, w - bar, tight);
    Places {
        size: Size {
            w,
            h: (tall + below.1).min(room.h),
        },
        page,
        tall,
        below: below.0,
        below_tall: below.1,
    }
}

/// The text, and below it the box when `tight`.
fn upper_part(
    layout: &Layout,
    measure: Measure<'_>,
    scale: Scale,
    w: i32,
    tight: bool,
) -> (Vec<Placed>, i32) {
    let (side, between) = (scale.px(SIDE), scale.px(BETWEEN));
    let w = (w - 2 * side + scale.px(SIDE / 2)).max(1);
    let mut placer = Placer::new(measure, scale, Ground::Page);
    let mut y = scale.px(14);
    y = placer.text((side, y), w, &layout.main_line, Face::Headline, Ink::Blue) + between;
    for paragraph in &layout.paragraphs {
        let face = if paragraph.bold {
            Face::Bold
        } else {
            Face::Body
        };
        y = placer.text((side, y), w, &paragraph.text, face, Ink::Plain) + between;
    }
    if tight {
        y = placer.line(side, y, w) + between;
        y = choice(&mut placer, layout, (side, y), w) + between;
        y = placer.text((side, y), w, &layout.footer, Face::Body, Ink::Dim) + between;
    }
    (placer.out, y + scale.px(4))
}

/// The two buttons, and beside and below them the box and the last line when there is `room`.
fn lower_part(
    layout: &Layout,
    measure: Measure<'_>,
    scale: Scale,
    w: i32,
    room: bool,
) -> (Vec<Placed>, i32) {
    let (side, above, gap) = (scale.px(SIDE), scale.px(12), scale.px(BUTTON_GAP));
    let mut placer = Placer::new(measure, scale, Ground::Edge);
    let sizes = layout
        .buttons
        .each_ref()
        .map(|(_, words)| placer.button_size(words));
    let buttons_w = sizes.iter().map(|size| size.w).sum::<i32>() + gap;
    let buttons_h = sizes.iter().map(|size| size.h).max().unwrap_or(0);

    let top = placer.line(0, 0, w) + above;
    let mut bottom = top;
    if room {
        let box_w = (w - 2 * side - buttons_w - scale.px(16)).max(1);
        bottom = choice(&mut placer, layout, (side, top), box_w);
    }
    let mut x = (w - side - buttons_w).max(0);
    for ((id, words), size) in layout.buttons.iter().zip(sizes) {
        let place = Place {
            x,
            y: top,
            w: size.w,
            h: buttons_h,
        };
        let main = *id == layout.default_button;
        let id = u16::try_from(*id).unwrap_or(0);
        placer.put(
            Kind::Button { main },
            id,
            words,
            Face::Body,
            Ink::Plain,
            place,
        );
        x += size.w + gap;
    }
    if let Some(last) = placer.out.last_mut() {
        last.follows = true;
    }
    bottom = bottom.max(top + buttons_h) + above;
    if room {
        let y = placer.line(0, bottom, w) + scale.px(8);
        let text_w = (w - 2 * side).max(1);
        bottom =
            placer.text((side, y), text_w, &layout.footer, Face::Body, Ink::Dim) + scale.px(10);
    }
    (placer.out, bottom)
}

/// The title of the choice, the box and the line below it. Gives the row below them.
fn choice(placer: &mut Placer<'_>, layout: &Layout, at: (i32, i32), w: i32) -> i32 {
    let (x, y) = at;
    let y = placer.text((x, y), w, &layout.box_title, Face::Bold, Ink::Plain) + placer.scale.px(3);
    let h = placer.tick_height(&layout.box_words, w);
    placer.put(
        Kind::Tick {
            on: layout.box_ticked,
        },
        BOX,
        &layout.box_words,
        Face::Body,
        Ink::Plain,
        Place { x, y, w, h },
    );
    match &layout.below_box {
        Some(words) => {
            let y = y + h + placer.scale.px(4);
            placer.text((x, y), w, words, Face::Bold, Ink::Plain)
        }
        None => y + h,
    }
}

#[cfg(test)]
mod tests {
    use ccomem_notice::notice;

    use super::{places, Places, BOX};
    use crate::face::{Face, Scale, Size};
    use crate::layout::{layout, Before, Layout};
    use crate::place::{testkit::measure, Kind, Placed};

    fn shown(before: Before) -> Layout {
        let notice = notice("cco.ccoverwatch.com").expect("a good name for a site");
        layout(&notice, before).expect("a notice the window can show")
    }

    const NEW: Before = Before::New { ticked_once: true };

    /// The screens and scales that the notice has to fit on: 100, 150 and 225 percent, and
    /// text at twice its size, on a large screen and on one of 1366 by 768.
    fn every_screen() -> Vec<(Scale, Size)> {
        let mut screens = Vec::new();
        for (w, h) in [(3400, 1350), (1900, 1000), (1350, 690)] {
            for dpi in [96, 144, 216] {
                for text in [100, 200] {
                    screens.push((Scale { dpi, text }, Size { w, h }));
                }
            }
        }
        screens
    }

    fn at(scale: Scale, room: Size) -> Places {
        places(&shown(NEW), &measure(scale), scale, room, scale.px(17))
    }

    fn button(placed: &Placed) -> bool {
        matches!(placed.kind, Kind::Button { .. })
    }

    /// Whatever the screen, the window fits on it, both buttons stand wholly in the part that
    /// does not scroll, and some of the text is seen above them.
    #[test]
    fn the_buttons_are_always_seen() {
        for (scale, room) in every_screen() {
            let places = at(scale, room);

            assert!(places.size.w <= room.w && places.size.h <= room.h);
            let buttons: Vec<_> = places.below.iter().filter(|one| button(one)).collect();
            assert_eq!(buttons.len(), 2, "{scale:?} {room:?}");
            for one in buttons {
                let place = one.place;
                assert!(place.x >= 0 && place.x + place.w <= places.size.w);
                assert!(place.y >= 0 && place.bottom() <= places.below_tall);
            }
            assert!(places.size.h - places.below_tall >= room.h / 4, "{scale:?}");
        }
    }

    /// Every text stands once, above or below, inside the width, on no other text, and with
    /// all the room it needs.
    #[test]
    fn every_text_has_its_room() {
        for (scale, room) in every_screen() {
            let layout = shown(NEW);
            let places = at(scale, room);
            let (above, below) = (&places.page, &places.below);
            let all: Vec<&Placed> = above.iter().chain(below).collect();

            let mut expected = vec![&layout.main_line, &layout.box_title, &layout.box_words];
            expected.extend(layout.paragraphs.iter().map(|one| &one.text));
            expected.extend(&layout.below_box);
            expected.extend([&layout.footer, &layout.buttons[0].1, &layout.buttons[1].1]);
            for text in expected {
                assert_eq!(
                    all.iter().filter(|one| one.text == *text).count(),
                    1,
                    "{text}"
                );
            }
            for (part, tall) in [(above, places.tall), (below, places.below_tall)] {
                for (number, one) in part.iter().enumerate() {
                    let place = one.place;
                    assert!(
                        place.x >= 0 && place.x + place.w <= places.size.w,
                        "{one:?}"
                    );
                    assert!(place.y >= 0 && place.bottom() <= tall, "{one:?}");
                    if one.kind == Kind::Text && !one.text.is_empty() {
                        let needed = measure(scale)(&one.text, one.face, place.w);
                        assert!(needed.h <= place.h && needed.w <= place.w, "{one:?}");
                    }
                    for other in &part[number + 1..] {
                        assert!(!place.touches(other.place), "{one:?} {other:?}");
                    }
                }
            }
        }
    }

    /// On an ordinary screen the box stands below beside the buttons. Where the letters leave
    /// too little room, it goes to the end of the text, and the text scrolls.
    #[test]
    fn the_box_moves_up_when_there_is_no_room() {
        let has_box = |part: &[Placed]| part.iter().any(|one| one.id == BOX);

        let roomy = at(Scale { dpi: 96, text: 100 }, Size { w: 1900, h: 1000 });
        assert!(has_box(&roomy.below) && !has_box(&roomy.page));
        assert_eq!(
            roomy.size.h,
            roomy.tall + roomy.below_tall,
            "nothing scrolls"
        );

        let tight = at(
            Scale {
                dpi: 216,
                text: 200,
            },
            Size { w: 1350, h: 690 },
        );
        assert!(has_box(&tight.page) && !has_box(&tight.below));
        assert!(tight.size.h < tight.tall + tight.below_tall);
    }

    /// Box, "I agree", "Cancel": the order in which the controls are made is the order in
    /// which the Tab key goes.
    #[test]
    fn the_order_is_box_agree_cancel() {
        for (scale, room) in every_screen() {
            let places = at(scale, room);
            let order: Vec<u16> = places
                .page
                .iter()
                .chain(&places.below)
                .map(|one| one.id)
                .filter(|id| *id != 0)
                .collect();

            assert_eq!(order, [BOX, 100, 2]);
        }
    }

    /// The title of the choice is bold and stands right above the box, and Cancel is the
    /// button that Enter presses.
    #[test]
    fn the_title_is_bold_and_cancel_is_the_main_button() {
        let places = at(Scale { dpi: 96, text: 100 }, Size { w: 1900, h: 1000 });

        let title = places
            .below
            .iter()
            .position(|one| one.text == "Contribute to Known Players")
            .expect("the title is there");
        assert_eq!(places.below[title].face, Face::Bold);
        let below = &places.below[title + 1];
        assert_eq!(below.id, BOX);
        assert_eq!(below.place.x, places.below[title].place.x);
        assert!(below.place.y - places.below[title].place.bottom() < 8);
        for one in places.below.iter().filter(|one| button(one)) {
            assert_eq!(one.kind, Kind::Button { main: one.id == 2 });
        }
    }
}
