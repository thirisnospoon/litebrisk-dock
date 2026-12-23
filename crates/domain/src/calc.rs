//! The launchpad's calculator: what a typed line comes to.

/// Deeper brackets than anyone types; the parser calls itself for each.
const MAX_DEPTH: u32 = 32;
/// Digits a result is shown with, fewer than a double holds, so 0.1+0.2 shows as 0.3.
const DIGITS: usize = 12;

/// The answer to a line like `125*3`, ready to show; `None` when the line is not a sum, has no
/// operation in it, or has no answer.
///
/// Takes `+ - * / ^`, brackets and `%`: `200*15%` is 30, and `200+10%` adds a tenth of 200. A
/// comma counts as the decimal point.
#[must_use]
pub fn answer(line: &str) -> Option<String> {
    let mut parser = Parser {
        rest: line,
        depth: 0,
        operations: 0,
    };
    let value = parser.sum()?;
    parser.skip_space();
    (parser.rest.is_empty() && parser.operations > 0 && value.is_finite()).then(|| shown(value))
}

fn shown(value: f64) -> String {
    if value == 0.0 {
        return "0".into();
    }
    let magnitude = value.abs().log10().floor() as i32;
    if !(-6..15).contains(&magnitude) {
        let text = format!("{value:.*e}", DIGITS - 1);
        let (digits, exponent) = text.split_once('e').unwrap_or((&text, "0"));
        return format!("{}e{exponent}", trimmed(digits));
    }
    let decimals = (DIGITS as i32 - 1 - magnitude).max(0) as usize;
    trimmed(&format!("{value:.decimals$}")).to_owned()
}

fn trimmed(digits: &str) -> &str {
    if digits.contains('.') {
        digits.trim_end_matches('0').trim_end_matches('.')
    } else {
        digits
    }
}

struct Parser<'a> {
    rest: &'a str,
    depth: u32,
    operations: u32,
}

/// A value, and whether it was written as a percentage.
type Term = (f64, bool);

impl Parser<'_> {
    fn skip_space(&mut self) {
        self.rest = self.rest.trim_start();
    }

    /// Takes the next character when it is one of `wanted`.
    fn take(&mut self, wanted: &[char]) -> Option<char> {
        self.skip_space();
        let next = self.rest.chars().next().filter(|c| wanted.contains(c))?;
        self.rest = &self.rest[next.len_utf8()..];
        Some(next)
    }

    fn operator(&mut self, wanted: &[char]) -> Option<char> {
        let found = self.take(wanted)?;
        self.operations += 1;
        Some(found)
    }

    fn sum(&mut self) -> Option<f64> {
        let (mut total, _) = self.product()?;
        while let Some(sign) = self.operator(&['+', '-', '−', '–']) {
            let (value, percent) = self.product()?;
            let value = if percent { total * value } else { value };
            total += if sign == '+' { value } else { -value };
        }
        Some(total)
    }

    fn product(&mut self) -> Option<Term> {
        let (mut total, mut percent) = self.signed()?;
        while let Some(sign) = self.operator(&['*', '×', '·', '/', '÷']) {
            let (value, _) = self.signed()?;
            percent = false;
            if matches!(sign, '*' | '×' | '·') {
                total *= value;
            } else {
                total /= value;
            }
        }
        Some((total, percent))
    }

    /// A minus binds weaker than a power: `-2^2` is -4.
    fn signed(&mut self) -> Option<Term> {
        let mut negative = false;
        while let Some(sign) = self.take(&['+', '-', '−', '–']) {
            negative ^= sign != '+';
        }
        let (value, percent) = self.power()?;
        Some((if negative { -value } else { value }, percent))
    }

    fn power(&mut self) -> Option<Term> {
        let base = self.value()?;
        if self.operator(&['^']).is_none() {
            return Some(base);
        }
        self.enter()?;
        let (exponent, _) = self.signed()?;
        self.depth -= 1;
        Some((base.0.powf(exponent), false))
    }

    fn value(&mut self) -> Option<Term> {
        let value = if self.take(&['(']).is_some() {
            self.enter()?;
            let value = self.sum()?;
            self.depth -= 1;
            self.take(&[')'])?;
            value
        } else {
            self.number()?
        };
        if self.operator(&['%']).is_some() {
            return Some((value / 100.0, true));
        }
        Some((value, false))
    }

    fn enter(&mut self) -> Option<()> {
        self.depth += 1;
        (self.depth <= MAX_DEPTH).then_some(())
    }

    fn number(&mut self) -> Option<f64> {
        self.skip_space();
        let end = self
            .rest
            .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == ','))
            .unwrap_or(self.rest.len());
        let (digits, rest) = self.rest.split_at(end);
        // The standard parser also takes "inf" and exponents, which never get here.
        let value = digits.replace(',', ".").parse().ok()?;
        self.rest = rest;
        Some(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is(line: &str, expected: &str) {
        assert_eq!(answer(line).as_deref(), Some(expected), "{line}");
    }

    #[test]
    fn sums_are_worked_out_in_order() {
        is("125*3", "375");
        is("2+2*2", "6");
        is("(2+2)*2", "8");
        is("10-4-3", "3");
        is("2^3^2", "512");
        is("-2^2", "-4");
        is("2*-3", "-6");
        is(" 7 / 2 ", "3.5");
        is("1,5+1.5", "3");
        is("6 × 7 ÷ 2", "21");
    }

    #[test]
    fn percentages_are_of_what_comes_before() {
        is("200*15%", "30");
        is("200+10%", "220");
        is("200-10%", "180");
        is("15%", "0.15");
    }

    #[test]
    fn answers_have_no_noise() {
        is("0.1+0.2", "0.3");
        is("1/3", "0.333333333333");
        is("5-5", "0");
        is("10^20", "1e20");
        is("1/10^9", "1e-9");
        is("100*10", "1000");
    }

    #[test]
    fn what_is_no_sum_has_no_answer() {
        for line in [
            "", "42", "chrome", "7-", "7-zip", "(1+2", "1+2)", "1/0", "0/0", "1..2+1", "*3",
            "9^9^9^9", "c++",
        ] {
            assert_eq!(answer(line), None, "{line}");
        }
        assert_eq!(answer(&"(".repeat(100_000)), None);
        assert_eq!(answer(&format!("1+{}1", "2^".repeat(100_000))), None);
    }
}
