// The list of countries for a phone number.

use cranpose::{prelude::*, text::FontWeight};

use crate::{
    data::{COUNTRIES, Country},
    list_actions::ActionDialog,
    theme::{CrangramPalette, text_style},
    widgets::{
        Callback, CrangramVerticalScrollbar, InputFieldSpec, StyledTextField, glass_modal_modifier,
        single_line_options,
    },
};

#[composable]
pub(crate) fn CountryPicker(
    palette: CrangramPalette,
    on_choose: impl Fn(&'static Country) + Clone + 'static,
    on_dismiss: impl Fn() + 'static,
) {
    let query = remember(|| TextFieldState::new("")).with(|state| *state);
    ActionDialog(Callback::new(on_dismiss), move |place| {
        let on_choose = on_choose.clone();
        Column(
            glass_modal_modifier(
                place
                    .padding(16.0)
                    .width_in(0.0, 420.0)
                    .test_tag("country-picker"),
                28.0,
                palette,
            )
            .padding(18.0),
            ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(12.0)),
            move || {
                Text(
                    "Country",
                    Modifier::empty(),
                    text_style(22.0, FontWeight::BOLD, palette.text_primary),
                );
                StyledTextField(
                    query,
                    InputFieldSpec::single_line("Name or code"),
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("country-search"),
                    palette,
                );
                Countries(query, palette, on_choose.clone());
            },
        );
    });
}

#[composable]
fn Countries(
    query: TextFieldState,
    palette: CrangramPalette,
    on_choose: impl Fn(&'static Country) + Clone + 'static,
) {
    let found: Vec<&'static Country> = query.with_text(|text| {
        COUNTRIES
            .iter()
            .filter(|country| country.answers(text))
            .collect()
    });
    let list = rememberLazyListState();
    Box(
        Modifier::empty()
            .fill_max_width()
            .weight_with_fill(1.0, false)
            .height(460.0)
            .clip_to_bounds(),
        BoxSpec::new(),
        move || {
            let found = found.clone();
            let on_choose = on_choose.clone();
            LazyColumn(
                Modifier::empty().fill_max_size(),
                list,
                LazyColumnSpec::new(),
                move |scope| {
                    let found = found.clone();
                    let on_choose = on_choose.clone();
                    scope.items(LazyItems::new(found.len()), move |index| {
                        let on_choose = on_choose.clone();
                        let country = found[index];
                        CountryLine(country, palette, move || on_choose(country));
                    });
                },
            );
            CrangramVerticalScrollbar(
                list,
                palette,
                Modifier::empty().align(Alignment::CENTER_END),
            );
        },
    );
}

#[composable]
fn CountryLine(country: &'static Country, palette: CrangramPalette, on_click: impl Fn() + 'static) {
    Row(
        Modifier::empty()
            .fill_max_width()
            .height(50.0)
            .clickable(move |_: Point| on_click())
            .padding_each(2.0, 0.0, 14.0, 0.0)
            .test_tag(format!("country-{}", country.iso)),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(12.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            Text(
                country.flag(),
                Modifier::empty().hide_from_accessibility(),
                text_style(24.0, FontWeight::NORMAL, palette.text_primary),
            );
            TextWithOptions(
                country.name,
                Modifier::empty().weight(1.0),
                text_style(16.0, FontWeight::MEDIUM, palette.text_primary),
                single_line_options(),
            );
            Text(
                format!("+{}", country.code),
                Modifier::empty(),
                text_style(15.0, FontWeight::NORMAL, palette.text_secondary),
            );
        },
    );
}
