const assert = require('node:assert/strict');
const jwt = require('./node-jsonwebtoken');
const number = require('./money.cjs');
const bigint = require('./big.cjs');
const rows = require('node:fs').readFileSync('vectors', 'utf8').trim().split('\n');
const counts = { jwt: 0, split: 0, rounding: 0, excess: 0 };
const key = require('node:crypto').randomBytes(32);

function split(lib, amount, ratios) {
  const money = lib.dinero({ amount, currency: lib.USD });
  return lib.allocate(money, ratios).map(part => part.toJSON().amount);
}

assert.throws(() => split(number, 100, [0, 0]), /ratios/i);
for (const line of rows) {
  const [kind, ...fields] = line.split(' ');
  if (!Object.hasOwn(counts, kind)) continue;
  counts[kind]++;
  if (kind === 'jwt') {
    const [clockTimestamp, nbf, exp, iat, maxAge, clockTolerance] = fields.map(Number);
    const token = jwt.sign({ nbf, exp, iat }, key);
    const verify = () => jwt.verify(token, key, { clockTimestamp, maxAge, clockTolerance });
    if (fields.at(-1) === 'true') assert.equal(verify().iat, iat);
    else assert.throws(verify, err => ['TokenExpiredError', 'NotBeforeError'].includes(err.name));
    continue;
  }
  const [total, a, b, left, right] = fields.map(Number);
  const actual = split(number, total, [a, b]);
  assert.deepEqual(split(bigint, BigInt(total), [BigInt(a), BigInt(b)]), [BigInt(left), BigInt(right)]);
  if (kind === 'split') assert.deepEqual(actual, [left, right]);
  else {
    const observed = kind === 'rounding' ? [899999999, 100000000] : [4619076540892816, 4388122713848175];
    assert.deepEqual(actual, observed);
    assert.notDeepEqual(actual, [left, right]);
    console.log(kind, { total, a, b, expected: [left, right], actual });
  }
}
assert.deepEqual(counts, { jwt: 16, split: 49, rounding: 1, excess: 1 });
console.log(counts);

// Separate practical checks against Dinero's BigInt implementation.
// These are outside the Axiom vector counts above.
const amounts = [1, 99, 100, 101, 9999, 10000, 10001, 999999, 1000000,
  99999999, 100000000, 999999999, 1000000000];
let percentages = 0;
for (const total of amounts) {
  for (let pct = 1; pct < 100; pct++) {
    const weights = [pct, 100 - pct];
    assert.deepEqual(split(number, total, weights).map(BigInt),
      split(bigint, BigInt(total), weights.map(BigInt)));
    percentages++;
  }
}
assert.equal(percentages, 1287);
console.log('Dinero whole percentage splits matched BigInt:', percentages);

// Existing upstream issue #892 uses three recipients and unusually large weights.
const weights = [3002399751580333, 1000000000000000, 501199875790167];
assert.deepEqual(split(number, 3, weights), [3, 0, 0]);
assert.deepEqual(split(bigint, 3n, weights.map(BigInt)), [2n, 1n, 0n]);
console.log('Separately reproduced Dinero #892 (three cents)');
