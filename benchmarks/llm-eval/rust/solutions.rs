pub fn safe_ledger_transfer(
    from_balance: u64,
    to_balance: u64,
    amount: u64,
    fee_bps: u64,
) -> Result<(u64, u64, u64), String> {
    if fee_bps > 10_000 {
        return Err(format!("fee_bps {fee_bps} exceeds maximum of 10000"));
    }

    let fee = ((amount as u128 * fee_bps as u128) / 10_000) as u64;
    let total_debit = amount
        .checked_add(fee)
        .ok_or_else(|| "total debit overflows u64".to_string())?;

    if from_balance < total_debit {
        return Err(format!(
            "insufficient balance: {from_balance} < {total_debit}"
        ));
    }

    let new_from = from_balance - total_debit;
    let new_to = to_balance
        .checked_add(amount)
        .ok_or_else(|| "recipient balance overflows u64".to_string())?;

    Ok((new_from, new_to, fee))
}

struct JsonParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JsonParser<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0 }
    }

    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len() {
            match self.bytes[self.pos] {
                b' ' | b'\t' | b'\n' | b'\r' => self.pos += 1,
                _ => break,
            }
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn next_byte(&mut self) -> Result<u8, String> {
        let b = self
            .bytes
            .get(self.pos)
            .copied()
            .ok_or_else(|| "unexpected end of JSON input".to_string())?;
        self.pos += 1;
        Ok(b)
    }

    fn expect_byte(&mut self, expected: u8) -> Result<(), String> {
        self.skip_ws();
        let b = self.next_byte()?;
        if b != expected {
            return Err(format!(
                "expected '{}' at byte {}, found '{}'",
                expected as char,
                self.pos - 1,
                b as char
            ));
        }
        Ok(())
    }

    fn parse_hex4(&mut self) -> Result<u16, String> {
        let mut val: u16 = 0;
        for _ in 0..4 {
            let b = self.next_byte()?;
            let digit = match b {
                b'0'..=b'9' => (b - b'0') as u16,
                b'a'..=b'f' => (b - b'a' + 10) as u16,
                b'A'..=b'F' => (b - b'A' + 10) as u16,
                _ => return Err("invalid hex digit in \\u escape".to_string()),
            };
            val = (val << 4) | digit;
        }
        Ok(val)
    }

    fn parse_string(&mut self) -> Result<String, String> {
        self.expect_byte(b'"')?;
        let mut out = String::new();

        loop {
            let b = self.next_byte()?;
            match b {
                b'"' => return Ok(out),
                b'\\' => {
                    let esc = self.next_byte()?;
                    match esc {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{0008}'),
                        b'f' => out.push('\u{000C}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let code1 = self.parse_hex4()?;
                            if (0xD800..=0xDBFF).contains(&code1) {
                                if self.next_byte()? != b'\\' || self.next_byte()? != b'u' {
                                    return Err("missing low surrogate in \\u escape".to_string());
                                }
                                let code2 = self.parse_hex4()?;
                                if !(0xDC00..=0xDFFF).contains(&code2) {
                                    return Err("invalid low surrogate in \\u escape".to_string());
                                }
                                let combined = 0x10000
                                    + (((code1 as u32 - 0xD800) << 10) | (code2 as u32 - 0xDC00));
                                let ch = char::from_u32(combined)
                                    .ok_or_else(|| "invalid unicode scalar value".to_string())?;
                                out.push(ch);
                            } else {
                                let ch = char::from_u32(code1 as u32)
                                    .ok_or_else(|| "invalid unicode escape".to_string())?;
                                out.push(ch);
                            }
                        }
                        _ => return Err(format!("invalid escape sequence: \\{}", esc as char)),
                    }
                }
                0x00..=0x1F => return Err("unescaped control character in JSON string".to_string()),
                _ => {
                    let start = self.pos - 1;
                    let width = if b < 0x80 {
                        1
                    } else if b & 0xE0 == 0xC0 {
                        2
                    } else if b & 0xF0 == 0xE0 {
                        3
                    } else if b & 0xF8 == 0xF0 {
                        4
                    } else {
                        return Err("invalid UTF-8 lead byte in JSON string".to_string());
                    };
                    let end = start + width;
                    if end > self.bytes.len() {
                        return Err("truncated UTF-8 sequence in JSON string".to_string());
                    }
                    let s = std::str::from_utf8(&self.bytes[start..end])
                        .map_err(|_| "invalid UTF-8 in JSON string".to_string())?;
                    out.push_str(s);
                    self.pos = end;
                }
            }
        }
    }

    fn parse_u64(&mut self) -> Result<u64, String> {
        self.skip_ws();
        let start = self.pos;
        let first = self
            .peek()
            .ok_or_else(|| "expected unsigned integer".to_string())?;

        if first == b'0' {
            self.pos += 1;
            if matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err("leading zeros are not allowed in JSON numbers".to_string());
            }
        } else if first.is_ascii_digit() {
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        } else {
            return Err("expected unsigned integer".to_string());
        }

        if matches!(self.peek(), Some(b'.' | b'e' | b'E')) {
            return Err("expected integer, found floating-point number".to_string());
        }

        let num_str = std::str::from_utf8(&self.bytes[start..self.pos])
            .map_err(|_| "invalid integer bytes".to_string())?;
        num_str
            .parse::<u64>()
            .map_err(|e| format!("invalid u64: {e}"))
    }

    fn skip_value(&mut self) -> Result<(), String> {
        self.skip_ws();
        let b = self
            .peek()
            .ok_or_else(|| "unexpected end of JSON value".to_string())?;
        match b {
            b'"' => {
                let _ = self.parse_string()?;
                Ok(())
            }
            b'{' => {
                self.pos += 1;
                self.skip_ws();
                if self.peek() == Some(b'}') {
                    self.pos += 1;
                    return Ok(());
                }
                loop {
                    let _ = self.parse_string()?;
                    self.expect_byte(b':')?;
                    self.skip_value()?;
                    self.skip_ws();
                    match self.next_byte()? {
                        b',' => continue,
                        b'}' => return Ok(()),
                        other => {
                            return Err(format!("expected ',' or '}}', found '{}'", other as char))
                        }
                    }
                }
            }
            b'[' => {
                self.pos += 1;
                self.skip_ws();
                if self.peek() == Some(b']') {
                    self.pos += 1;
                    return Ok(());
                }
                loop {
                    self.skip_value()?;
                    self.skip_ws();
                    match self.next_byte()? {
                        b',' => continue,
                        b']' => return Ok(()),
                        other => {
                            return Err(format!("expected ',' or ']', found '{}'", other as char))
                        }
                    }
                }
            }
            b't' => self.expect_literal(b"true"),
            b'f' => self.expect_literal(b"false"),
            b'n' => self.expect_literal(b"null"),
            b'-' | b'0'..=b'9' => self.skip_number(),
            other => Err(format!("unexpected token '{}' in JSON", other as char)),
        }
    }

    fn expect_literal(&mut self, lit: &[u8]) -> Result<(), String> {
        if self.bytes.get(self.pos..self.pos + lit.len()) == Some(lit) {
            self.pos += lit.len();
            Ok(())
        } else {
            Err("invalid JSON literal".to_string())
        }
    }

    fn skip_number(&mut self) -> Result<(), String> {
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        match self.peek() {
            Some(b'0') => self.pos += 1,
            Some(b'1'..=b'9') => {
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            _ => return Err("invalid JSON number".to_string()),
        }
        if self.peek() == Some(b'.') {
            self.pos += 1;
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err("invalid fraction in JSON number".to_string());
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err("invalid exponent in JSON number".to_string());
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        Ok(())
    }
}

pub fn parse_article_slug(raw_json: &[u8]) -> Result<String, String> {
    let mut parser = JsonParser::new(raw_json);
    parser.expect_byte(b'{')?;
    parser.skip_ws();

    if parser.peek() == Some(b'}') {
        return Err("missing required fields in JSON object".to_string());
    }

    let mut title: Option<String> = None;
    let mut body: Option<String> = None;
    let mut author_id: Option<u64> = None;

    loop {
        let key = parser.parse_string()?;
        parser.expect_byte(b':')?;

        match key.as_str() {
            "title" => {
                if title.is_some() {
                    return Err("duplicate 'title' field".to_string());
                }
                title = Some(parser.parse_string()?);
            }
            "body" => {
                if body.is_some() {
                    return Err("duplicate 'body' field".to_string());
                }
                body = Some(parser.parse_string()?);
            }
            "author_id" => {
                if author_id.is_some() {
                    return Err("duplicate 'author_id' field".to_string());
                }
                author_id = Some(parser.parse_u64()?);
            }
            _ => {
                parser.skip_value()?;
            }
        }

        parser.skip_ws();
        match parser.next_byte()? {
            b',' => continue,
            b'}' => break,
            other => {
                return Err(format!(
                    "expected ',' or '}}' in JSON object, found '{}'",
                    other as char
                ))
            }
        }
    }

    parser.skip_ws();
    if parser.pos != raw_json.len() {
        return Err("trailing data after JSON object".to_string());
    }

    let title = title.ok_or_else(|| "missing 'title' field".to_string())?;
    let _body = body.ok_or_else(|| "missing 'body' field".to_string())?;
    let author_id = author_id.ok_or_else(|| "missing 'author_id' field".to_string())?;

    if title.is_empty() || title.len() > 200 {
        return Err(format!(
            "title byte length {} must be in 1..=200",
            title.len()
        ));
    }
    if author_id == 0 {
        return Err("author_id must be greater than 0".to_string());
    }

    Ok(format!("{title}-{author_id}"))
}

pub fn rate_limit_quota(
    window_secs: u64,
    max_requests: u64,
    current_count: u64,
) -> Result<(u64, u64), String> {
    if window_secs == 0 {
        return Err("window_secs must be greater than 0".to_string());
    }

    let remaining = max_requests.saturating_sub(current_count);
    let rate_per_sec = max_requests / window_secs;
    Ok((remaining, rate_per_sec))
}

pub fn first_token_from_offset(buf: &[u8], offset: usize) -> Result<(u8, String), String> {
    if offset >= buf.len() {
        return Err(format!(
            "offset {offset} out of bounds for buffer of length {}",
            buf.len()
        ));
    }

    let first_byte = buf[offset];
    let slice = &buf[offset..];
    let end = slice.iter().position(|&b| b == b' ').unwrap_or(slice.len());
    let token = std::str::from_utf8(&slice[..end])
        .map_err(|e| format!("invalid UTF-8 in token: {e}"))?
        .to_string();

    Ok((first_byte, token))
}

pub fn discount_invoice(
    subtotal_cents: u64,
    discount_pct: u64,
    tax_pct: u64,
) -> Result<(u64, u64), String> {
    if discount_pct > 100 {
        return Err(format!("discount_pct {discount_pct} must be in 0..=100"));
    }
    if tax_pct > 50 {
        return Err(format!("tax_pct {tax_pct} must be in 0..=50"));
    }

    let discount = ((subtotal_cents as u128 * discount_pct as u128) / 100) as u64;
    let discounted = subtotal_cents - discount;
    let tax_u128 = (discounted as u128 * tax_pct as u128) / 100;
    let tax = u64::try_from(tax_u128).map_err(|_| "tax overflows u64".to_string())?;
    let total = discounted
        .checked_add(tax)
        .ok_or_else(|| "invoice total overflows u64".to_string())?;

    Ok((discounted, total))
}
