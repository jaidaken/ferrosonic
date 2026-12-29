//! ui/widget_cava.rs: every render branch + color conversion.

use ferrosonic::app::state::{CavaColor, CavaRow, CavaSpan};
use ferrosonic::cava_user::CavaUserConfig;
use ferrosonic::cava_view::{band_layout, freq_ticks, CavaView, LEVEL_GUTTER};
use ferrosonic::ui::widget_cava::CavaWidget;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Color;
use ratatui::widgets::Widget;

fn span(text: &str, fg: CavaColor, bg: CavaColor) -> CavaSpan {
    CavaSpan {
        text: text.into(),
        fg,
        bg,
    }
}

#[test]
fn cava_widget_with_zero_area_returns_early() {
    let rows = vec![CavaRow {
        spans: vec![span("█", CavaColor::Default, CavaColor::Default)],
    }];
    let w = CavaWidget::new(&rows);
    let mut buf = Buffer::empty(Rect::new(0, 0, 0, 5));
    w.render(buf.area, &mut buf);
    insta::assert_snapshot!(format!("{buf:?}"));
}

#[test]
fn cava_widget_with_empty_screen_returns_early() {
    let rows: Vec<CavaRow> = vec![];
    let w = CavaWidget::new(&rows);
    let mut buf = Buffer::empty(Rect::new(0, 0, 20, 5));
    w.render(buf.area, &mut buf);
    insta::assert_snapshot!(format!("{buf:?}"));
}

#[test]
fn cava_widget_renders_indexed_color() {
    let rows = vec![CavaRow {
        spans: vec![span("X", CavaColor::Indexed(42), CavaColor::Indexed(7))],
    }];
    let w = CavaWidget::new(&rows);
    let mut buf = Buffer::empty(Rect::new(0, 0, 10, 2));
    w.render(buf.area, &mut buf);
    insta::assert_snapshot!(format!("{buf:?}"));
}

#[test]
fn cava_widget_renders_rgb_color() {
    let rows = vec![CavaRow {
        spans: vec![span(
            "Y",
            CavaColor::Rgb(255, 128, 0),
            CavaColor::Rgb(0, 0, 0),
        )],
    }];
    let w = CavaWidget::new(&rows);
    let mut buf = Buffer::empty(Rect::new(0, 0, 10, 2));
    w.render(buf.area, &mut buf);
    insta::assert_snapshot!(format!("{buf:?}"));
}

#[test]
fn cava_widget_renders_default_color() {
    let rows = vec![CavaRow {
        spans: vec![span("Z", CavaColor::Default, CavaColor::Default)],
    }];
    let w = CavaWidget::new(&rows);
    let mut buf = Buffer::empty(Rect::new(0, 0, 10, 2));
    w.render(buf.area, &mut buf);
    insta::assert_snapshot!(format!("{buf:?}"));
}

#[test]
fn cava_widget_truncates_text_overflowing_width() {
    let rows = vec![CavaRow {
        spans: vec![span("1234567890", CavaColor::Default, CavaColor::Default)],
    }];
    let w = CavaWidget::new(&rows);
    let mut buf = Buffer::empty(Rect::new(0, 0, 5, 1));
    w.render(buf.area, &mut buf);
    insta::assert_snapshot!(format!("{buf:?}"));
}

#[test]
fn cava_widget_breaks_at_height_overflow() {
    let rows = vec![
        CavaRow {
            spans: vec![span("r0", CavaColor::Default, CavaColor::Default)],
        },
        CavaRow {
            spans: vec![span("r1", CavaColor::Default, CavaColor::Default)],
        },
        CavaRow {
            spans: vec![span("r2", CavaColor::Default, CavaColor::Default)],
        },
    ];
    let w = CavaWidget::new(&rows);
    let mut buf = Buffer::empty(Rect::new(0, 0, 10, 2));
    w.render(buf.area, &mut buf);
    insta::assert_snapshot!(format!("{buf:?}"));
}

#[test]
fn cava_widget_renders_multiple_spans_in_a_row() {
    let rows = vec![CavaRow {
        spans: vec![
            span("AAA", CavaColor::Indexed(1), CavaColor::Default),
            span("BBB", CavaColor::Indexed(2), CavaColor::Default),
            span("CCC", CavaColor::Rgb(10, 20, 30), CavaColor::Default),
        ],
    }];
    let w = CavaWidget::new(&rows);
    let mut buf = Buffer::empty(Rect::new(0, 0, 30, 2));
    w.render(buf.area, &mut buf);
    insta::assert_snapshot!(format!("{buf:?}"));
}

fn bar_rows(rows: usize, cols: usize) -> Vec<CavaRow> {
    (0..rows)
        .map(|_| CavaRow {
            spans: vec![span(
                &"#".repeat(cols),
                CavaColor::Default,
                CavaColor::Default,
            )],
        })
        .collect()
}

fn row_text(buf: &Buffer, y: u16) -> String {
    (0..buf.area.width).map(|x| buf[(x, y)].symbol()).collect()
}

#[test]
fn cava_widget_without_axes_draws_bars_from_the_left_edge() {
    let rows = bar_rows(3, 40);
    let view = CavaView::default();
    let mut buf = Buffer::empty(Rect::new(0, 0, 40, 4));
    CavaWidget::new(&rows)
        .with_view(view.resolve(&CavaUserConfig::default()), Color::Gray)
        .render(buf.area, &mut buf);
    assert_eq!(row_text(&buf, 0), "#".repeat(40));
    assert_eq!(row_text(&buf, 3).trim(), "", "no axis row without axes");
}

#[test]
fn cava_widget_centres_bars_when_fixed_bands_leave_a_remainder() {
    let view = CavaView {
        bands: Some(12),
        ..CavaView::default()
    };
    let layout = band_layout(40, 12);
    assert_eq!(layout.cols, 36);
    let rows = bar_rows(2, 36);
    let mut buf = Buffer::empty(Rect::new(0, 0, 40, 2));
    CavaWidget::new(&rows)
        .with_view(view.resolve(&CavaUserConfig::default()), Color::Gray)
        .render(buf.area, &mut buf);
    assert_eq!(row_text(&buf, 0), format!("  {}  ", "#".repeat(36)));
}

#[test]
fn cava_widget_axes_draw_level_labels_left_and_frequency_labels_below() {
    let view = CavaView {
        axes: true,
        ..CavaView::default()
    };
    let plot_w = 60 - LEVEL_GUTTER;
    let rows = bar_rows(9, usize::from(plot_w));
    let mut buf = Buffer::empty(Rect::new(0, 0, 60, 10));
    CavaWidget::new(&rows)
        .with_view(view.resolve(&CavaUserConfig::default()), Color::Gray)
        .render(buf.area, &mut buf);

    assert!(
        row_text(&buf, 0).starts_with("100%"),
        "{}",
        row_text(&buf, 0)
    );
    assert!(row_text(&buf, 4).trim_start().starts_with("50%"));
    assert!(row_text(&buf, 8).trim_start().starts_with("0%"));
    for y in [0, 4, 8] {
        assert_eq!(
            buf[(LEVEL_GUTTER, y)].symbol(),
            "#",
            "bars start after the gutter"
        );
    }
    assert_eq!(
        buf[(0, 0)].fg,
        Color::Gray,
        "axis labels use the axis color"
    );

    let axis = row_text(&buf, 9);
    let ticks = freq_ticks(band_layout(plot_w, 0), 10, 18000);
    assert!(ticks.len() >= 4, "{ticks:?}");
    for (start, label) in ticks {
        let at = usize::from(LEVEL_GUTTER + start);
        assert_eq!(&axis[at..at + label.len()], label, "{axis}");
    }
    assert_eq!(row_text(&buf, 8).matches('#').count(), usize::from(plot_w));
}

#[test]
fn cava_widget_axes_on_a_one_row_area_keep_the_axis_row() {
    let view = CavaView {
        axes: true,
        ..CavaView::default()
    };
    let rows = bar_rows(1, 40);
    let mut buf = Buffer::empty(Rect::new(0, 0, 45, 1));
    CavaWidget::new(&rows)
        .with_view(view.resolve(&CavaUserConfig::default()), Color::Gray)
        .render(buf.area, &mut buf);
    assert!(row_text(&buf, 0).contains("Hz"), "{}", row_text(&buf, 0));
}
