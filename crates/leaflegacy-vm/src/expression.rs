use leaflegacy_core::{EthornellError, Result};

fn parse_error<T>(message: impl Into<String>) -> Result<T> {
    Err(EthornellError::Parse(message.into()))
}

/// Evaluate the small integer expression language embedded in Escript numeric
/// operands. Retail Routes uses decimal/hex literals, regN reads, + - * /,
/// unary minus, and square-bracket grouping. Parentheses are accepted as well;
/// division follows C/Rust truncation toward zero and division by zero yields
/// zero, matching the surrounding VM arithmetic convention.
pub fn evaluate_expression(text: &str, registers: &[i32; 50]) -> Result<i32> {
    let mut parser = Parser {
        bytes: text.as_bytes(),
        position: 0,
        registers,
    };
    let value = parser.expr()?;
    parser.skip_space();
    if parser.position != parser.bytes.len() {
        return parse_error(format!(
            "trailing expression input at byte {} in {text:?}",
            parser.position
        ));
    }
    Ok(value)
}

struct Parser<'a> {
    bytes: &'a [u8],
    position: usize,
    registers: &'a [i32; 50],
}

impl<'a> Parser<'a> {
    fn skip_space(&mut self) {
        while self
            .bytes
            .get(self.position)
            .is_some_and(|byte| byte.is_ascii_whitespace())
        {
            self.position += 1;
        }
    }

    fn peek(&mut self) -> Option<u8> {
        self.skip_space();
        self.bytes.get(self.position).copied()
    }

    fn consume(&mut self, byte: u8) -> bool {
        if self.peek() == Some(byte) {
            self.position += 1;
            true
        } else {
            false
        }
    }

    fn expr(&mut self) -> Result<i32> {
        let mut value = self.term()?;
        loop {
            if self.consume(b'+') {
                value = value.wrapping_add(self.term()?);
            } else if self.consume(b'-') {
                value = value.wrapping_sub(self.term()?);
            } else {
                return Ok(value);
            }
        }
    }

    fn term(&mut self) -> Result<i32> {
        let mut value = self.factor()?;
        loop {
            if self.consume(b'*') {
                value = value.wrapping_mul(self.factor()?);
            } else if self.consume(b'/') {
                let divisor = self.factor()?;
                value = if divisor == 0 {
                    0
                } else {
                    value.wrapping_div(divisor)
                };
            } else if self.consume(b'%') {
                let divisor = self.factor()?;
                value = if divisor == 0 {
                    0
                } else {
                    value.wrapping_rem(divisor)
                };
            } else {
                return Ok(value);
            }
        }
    }

    fn factor(&mut self) -> Result<i32> {
        if self.consume(b'-') {
            return Ok(self.factor()?.wrapping_neg());
        }
        if self.consume(b'+') {
            return self.factor();
        }
        self.primary()
    }

    fn primary(&mut self) -> Result<i32> {
        if self.consume(b'(') {
            let value = self.expr()?;
            if !self.consume(b')') {
                return parse_error("unclosed parenthesized expression");
            }
            return Ok(value);
        }
        if self.consume(b'[') {
            let value = self.expr()?;
            if !self.consume(b']') {
                return parse_error("unclosed bracketed expression");
            }
            return Ok(value);
        }
        self.skip_space();
        if self
            .bytes
            .get(self.position..self.position + 3)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(b"reg"))
        {
            self.position += 3;
            let start = self.position;
            while self
                .bytes
                .get(self.position)
                .is_some_and(u8::is_ascii_digit)
            {
                self.position += 1;
            }
            if start == self.position {
                return parse_error("reg in expression has no register number");
            }
            let number = std::str::from_utf8(&self.bytes[start..self.position])
                .ok()
                .and_then(|text| text.parse::<usize>().ok())
                .ok_or_else(|| {
                    EthornellError::Parse("invalid expression register number".into())
                })?;
            return self.registers.get(number).copied().ok_or_else(|| {
                EthornellError::Parse(format!("expression register reg{number} is out of range"))
            });
        }
        let start = self.position;
        if self
            .bytes
            .get(self.position..self.position + 2)
            .is_some_and(|prefix| {
                prefix.len() == 2 && prefix[0] == b'0' && prefix[1].eq_ignore_ascii_case(&b'x')
            })
        {
            self.position += 2;
            let digits = self.position;
            while self
                .bytes
                .get(self.position)
                .is_some_and(u8::is_ascii_hexdigit)
            {
                self.position += 1;
            }
            if digits == self.position {
                return parse_error("hex literal has no digits");
            }
            let text = std::str::from_utf8(&self.bytes[digits..self.position])
                .map_err(|_| EthornellError::Parse("invalid hex literal".into()))?;
            return i32::from_str_radix(text, 16).map_err(|error| {
                EthornellError::Parse(format!("invalid hex literal {text:?}: {error}"))
            });
        }
        while self
            .bytes
            .get(self.position)
            .is_some_and(u8::is_ascii_digit)
        {
            self.position += 1;
        }
        if start == self.position {
            return parse_error(format!("expected expression value at byte {start}"));
        }
        let text = std::str::from_utf8(&self.bytes[start..self.position])
            .map_err(|_| EthornellError::Parse("invalid decimal literal".into()))?;
        text.parse::<i32>().map_err(|error| {
            EthornellError::Parse(format!("invalid decimal literal {text:?}: {error}"))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evaluates_retail_expression_shapes() {
        let mut registers = [0i32; 50];
        registers[0] = 3;
        registers[1] = 50;
        registers[2] = 100;
        assert_eq!(evaluate_expression("-1", &registers).unwrap(), -1);
        assert_eq!(
            evaluate_expression("256-[16*reg0]", &registers).unwrap(),
            208
        );
        assert_eq!(
            evaluate_expression("128-[reg0*2]", &registers).unwrap(),
            122
        );
        assert_eq!(evaluate_expression("128+0x100", &registers).unwrap(), 384);
        assert_eq!(
            evaluate_expression("reg1*127/reg2/100+128", &registers).unwrap(),
            128
        );
        assert_eq!(evaluate_expression("486-2", &registers).unwrap(), 484);
    }
}
