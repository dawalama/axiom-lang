/** Failure branch of a discriminated result. */
export type ErrResult = { ok: false; error: string };

/** Result of a safe ledger transfer. */
export type SafeLedgerTransferResult =
  | { ok: true; from_balance: number; to_balance: number; fee: number }
  | ErrResult;

/** Result of parsing an article slug from JSON. */
export type ParseArticleSlugResult =
  | { ok: true; slug: string }
  | ErrResult;

/** Result of computing rate-limit quota and rate per second. */
export type RateLimitQuotaResult =
  | { ok: true; remaining: number; rate_per_sec: number }
  | ErrResult;

/** Result of reading the first space-delimited token from a byte buffer. */
export type FirstTokenFromOffsetResult =
  | { ok: true; first_byte: number; token: string }
  | ErrResult;

/** Result of applying a discount and tax to an invoice subtotal. */
export type DiscountInvoiceResult =
  | { ok: true; discounted: number; total: number }
  | ErrResult;

const textEncoder = new TextEncoder();
const textDecoder = new TextDecoder("utf-8", { fatal: true });

function err(error: string): ErrResult {
  return { ok: false, error };
}

function isNonNegativeFinite(value: number): boolean {
  return Number.isFinite(value) && value >= 0;
}

/**
 * Transfers `amount` from `from_balance` to `to_balance` with a basis-points fee.
 */
export function safe_ledger_transfer(
  from_balance: number,
  to_balance: number,
  amount: number,
  fee_bps: number,
): SafeLedgerTransferResult {
  if (
    !isNonNegativeFinite(from_balance) ||
    !isNonNegativeFinite(to_balance) ||
    !isNonNegativeFinite(amount) ||
    !isNonNegativeFinite(fee_bps)
  ) {
    return err("All numeric inputs must be finite and non-negative");
  }
  if (fee_bps > 10000) {
    return err("fee_bps must be between 0 and 10000");
  }

  const fee = Math.floor((amount * fee_bps) / 10000);
  const total_debit = amount + fee;
  if (from_balance < total_debit) {
    return err("Insufficient from_balance");
  }

  return {
    ok: true,
    from_balance: from_balance - total_debit,
    to_balance: to_balance + amount,
    fee,
  };
}

/**
 * Parses a JSON article payload and builds a `<title>-<author_id>` slug.
 */
export function parse_article_slug(raw_json: string): ParseArticleSlugResult {
  let parsed: unknown;
  try {
    parsed = JSON.parse(raw_json);
  } catch {
    return err("Invalid JSON");
  }

  if (typeof parsed !== "object" || parsed === null || Array.isArray(parsed)) {
    return err("Expected a JSON object");
  }

  const record = parsed as Record<string, unknown>;
  const { title, body, author_id } = record;

  if (typeof title !== "string") {
    return err("title must be a string");
  }
  const titleBytes = textEncoder.encode(title).length;
  if (titleBytes < 1 || titleBytes > 200) {
    return err("title UTF-8 byte length must be between 1 and 200");
  }

  if (typeof body !== "string") {
    return err("body must be a string");
  }

  if (
    typeof author_id !== "number" ||
    !Number.isInteger(author_id) ||
    author_id <= 0
  ) {
    return err("author_id must be a positive integer");
  }

  return { ok: true, slug: `${title}-${author_id}` };
}

/**
 * Purely computes remaining request quota and floored requests-per-second rate.
 */
export function rate_limit_quota(
  window_secs: number,
  max_requests: number,
  current_count: number,
): RateLimitQuotaResult {
  if (
    !Number.isFinite(window_secs) ||
    window_secs <= 0 ||
    !isNonNegativeFinite(max_requests) ||
    !isNonNegativeFinite(current_count)
  ) {
    return err("Invalid rate limit inputs");
  }

  const remaining = Math.max(0, Math.min(max_requests, max_requests - current_count));
  const rate_per_sec = Math.floor(max_requests / window_secs);

  return { ok: true, remaining, rate_per_sec };
}

/**
 * Reads the first byte and UTF-8 token up to the next ASCII space from `offset`.
 */
export function first_token_from_offset(
  buf: Uint8Array,
  offset: number,
): FirstTokenFromOffsetResult {
  if (!(buf instanceof Uint8Array)) {
    return err("buf must be a Uint8Array");
  }
  if (!Number.isInteger(offset) || offset < 0 || offset >= buf.length) {
    return err("offset out of bounds");
  }

  const first_byte = buf[offset];
  let end = buf.indexOf(32, offset);
  if (end === -1) {
    end = buf.length;
  }

  try {
    const token = textDecoder.decode(buf.subarray(offset, end));
    return { ok: true, first_byte, token };
  } catch {
    return err("Invalid UTF-8 in token slice");
  }
}

/**
 * Applies a percentage discount (0..=100) then tax (0..=50) using floor division by 100.
 */
export function discount_invoice(
  subtotal_cents: number,
  discount_pct: number,
  tax_pct: number,
): DiscountInvoiceResult {
  if (
    !isNonNegativeFinite(subtotal_cents) ||
    !isNonNegativeFinite(discount_pct) ||
    !isNonNegativeFinite(tax_pct)
  ) {
    return err("Inputs must be finite and non-negative");
  }
  if (discount_pct > 100) {
    return err("discount_pct must be between 0 and 100");
  }
  if (tax_pct > 50) {
    return err("tax_pct must be between 0 and 50");
  }

  const discount = Math.floor((subtotal_cents * discount_pct) / 100);
  const discounted = subtotal_cents - discount;
  const tax = Math.floor((discounted * tax_pct) / 100);
  const total = discounted + tax;

  return { ok: true, discounted, total };
}
