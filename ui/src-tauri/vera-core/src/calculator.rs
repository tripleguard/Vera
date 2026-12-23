const MAX_EXPRESSION: usize = 160;
const MAX_NODES: usize = 32;
const MAX_VALUE: f64 = 1e15;

pub(crate) fn calculate(expression: &str) -> Result<String, &'static str> {
    let expression = expression.trim();
    if expression.is_empty() || expression.chars().count() > MAX_EXPRESSION {
        return Err("Выражение пустое или содержит больше 160 знаков.");
    }
    let normalized = expression
        .replace('×', "*")
        .replace('÷', "/")
        .replace('−', "-");
    let mut parser = Parser {
        input: normalized.as_bytes(),
        nodes: 0,
    };
    let value = parser.expression(0)?;
    parser.space();
    if !parser.input.is_empty() {
        return Err("Разрешены только числа, скобки и арифметические операции.");
    }
    Ok(if value == 0.0 {
        "0".into()
    } else {
        value.to_string()
    })
}

struct Parser<'a> {
    input: &'a [u8],
    nodes: usize,
}

impl<'a> Parser<'a> {
    fn space(&mut self) {
        self.input = self.input.trim_ascii_start();
    }

    fn take(&mut self, prefix: &[u8]) -> bool {
        if let Some(rest) = self.input.strip_prefix(prefix) {
            self.input = rest;
            true
        } else {
            false
        }
    }

    fn node(&mut self) -> Result<(), &'static str> {
        self.nodes += 1;
        if self.nodes > MAX_NODES {
            Err("Слишком сложное выражение.")
        } else {
            Ok(())
        }
    }

    fn expression(&mut self, minimum: u8) -> Result<f64, &'static str> {
        self.node()?;
        self.space();
        let mut left = if self.take(b"+") {
            self.expression(5)?
        } else if self.take(b"-") {
            -self.expression(5)?
        } else if self.take(b"(") {
            let value = self.expression(0)?;
            if !self.take(b")") {
                return Err("Ожидается закрывающая скобка.");
            }
            value
        } else {
            self.number()?
        };
        loop {
            self.space();
            let Some((operator, left_power, right_power)) = self.operator() else {
                break;
            };
            if left_power < minimum {
                break;
            }
            self.node()?;
            self.input = &self.input[operator.len()..];
            let right = self.expression(right_power)?;
            left = bounded(match operator {
                b"+" => left + right,
                b"-" => left - right,
                b"*" => left * right,
                b"**" if left.abs() <= 1e6 && right.abs() <= 12.0 => left.powf(right),
                b"**" => return Err("Слишком большая степень."),
                _ if right == 0.0 => return Err("Деление на ноль."),
                b"/" => left / right,
                b"//" => divide_with_remainder(left, right).0,
                b"%" => divide_with_remainder(left, right).1,
                _ => unreachable!(),
            })?;
        }
        Ok(left)
    }

    fn operator(&self) -> Option<(&'static [u8], u8, u8)> {
        [
            (&b"**"[..], 6, 5),
            (b"//", 3, 4),
            (b"+", 1, 2),
            (b"-", 1, 2),
            (b"*", 3, 4),
            (b"/", 3, 4),
            (b"%", 3, 4),
        ]
        .into_iter()
        .find(|(symbol, _, _)| self.input.starts_with(symbol))
    }

    fn number(&mut self) -> Result<f64, &'static str> {
        let start = self.input;
        let radix = match self.input {
            [b'0', b'x' | b'X', ..] => 16,
            [b'0', b'o' | b'O', ..] => 8,
            [b'0', b'b' | b'B', ..] => 2,
            _ => 10,
        };
        if radix != 10 {
            self.input = &self.input[2..];
            self.take(b"_");
            let digits = self.digits(radix)?;
            let value = u64::from_str_radix(&digits.replace('_', ""), radix)
                .map_err(|_| "Ожидается целое число.")?;
            return bounded(value as f64);
        }
        self.digits(10)?;
        if self.take(b".") {
            self.digits(10)?;
        }
        if self.take(b"e") || self.take(b"E") {
            if !self.take(b"+") {
                self.take(b"-");
            }
            self.digits(10)?;
        }
        let text = std::str::from_utf8(&start[..start.len() - self.input.len()]).unwrap();
        bounded(
            text.replace('_', "")
                .parse()
                .map_err(|_| "Ожидается число.")?,
        )
    }

    fn digits(&mut self, radix: u32) -> Result<&'a str, &'static str> {
        let count = self
            .input
            .iter()
            .take_while(|&&byte| char::from(byte).is_digit(radix) || byte == b'_')
            .count();
        let token = std::str::from_utf8(&self.input[..count]).unwrap();
        if token.starts_with('_') || token.ends_with('_') || token.contains("__") {
            return Err("Неверная запись числа.");
        }
        self.input = &self.input[count..];
        Ok(token)
    }
}

fn divide_with_remainder(left: f64, right: f64) -> (f64, f64) {
    let mut remainder = left % right;
    let mut quotient = (left - remainder) / right;
    if remainder != 0.0 && remainder.is_sign_negative() != right.is_sign_negative() {
        remainder += right;
        quotient -= 1.0;
    }
    (quotient.round(), remainder)
}

fn bounded(value: f64) -> Result<f64, &'static str> {
    if value.abs() <= MAX_VALUE {
        Ok(value)
    } else {
        Err("Результат выходит за допустимый диапазон.")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn precedence_and_signed_operations() {
        for (expression, expected) in [
            ("-2**2 + 2**3**2", "508"),
            ("2**-3", "0.125"),
            ("−7 // 3", "-3"),
            ("−7 % 3", "2"),
            ("7 % -3", "-2"),
            ("(1.25e2 + .5) × 4 ÷ 2", "251"),
            ("1.0 // 0.1", "9"),
            ("0x_FF + 0b10 + 1_000", "1257"),
        ] {
            assert_eq!(calculate(expression).unwrap(), expected);
        }
        for expression in ["1/0", "2**13", "1e999", "(-2)**0.5", "open('test')", "(1+2"] {
            assert!(calculate(expression).is_err(), "{expression}");
        }
    }
}
