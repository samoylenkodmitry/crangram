// The phone number a person types into the sign-in form.

use crate::data::Country;

const SHORTEST: usize = 7;

/// The chosen country and the text of the field. A text with a plus sign holds its own code.
#[derive(Clone, Copy)]
pub(crate) struct PhoneNumber<'a> {
    pub(crate) chosen: Option<&'static Country>,
    pub(crate) typed: &'a str,
}

impl PhoneNumber<'_> {
    fn typed_digits(&self) -> String {
        self.typed.chars().filter(char::is_ascii_digit).collect()
    }

    fn has_own_code(&self) -> bool {
        self.typed.trim_start().starts_with('+')
    }

    /// The country to show over the field.
    pub(crate) fn country(&self) -> Option<&'static Country> {
        if self.has_own_code() {
            Country::of_number(&self.typed_digits())
        } else {
            self.chosen
        }
    }

    /// The code to show before the field.
    pub(crate) fn code(&self) -> Option<&'static str> {
        self.chosen
            .filter(|_| !self.has_own_code())
            .map(|country| country.code)
    }

    /// The text of the field once `country` is chosen: the number without a code of its own.
    pub(crate) fn within(&self) -> Option<String> {
        let digits = self.has_own_code().then(|| self.typed_digits())?;
        let code = Country::of_number(&digits).map_or("", |country| country.code);
        digits.strip_prefix(code).map(str::to_owned)
    }

    /// The whole number, or `None` while it is too short.
    pub(crate) fn whole(&self) -> Option<String> {
        let typed = self.typed.trim();
        let number = match self.code() {
            Some(code) => format!("+{code} {typed}"),
            None => typed.to_owned(),
        };
        let digits = number.chars().filter(char::is_ascii_digit).count();
        (digits >= SHORTEST).then_some(number)
    }
}
