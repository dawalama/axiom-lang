const assert = require('node:assert/strict');
const fs = require('node:fs');
const {createMachine, initialTransition, transition} = require('xstate');

function region(first, second) {
  return {
    initial: 'Idle',
    states: {
      Idle: {on: {GO: [
        {guard: () => first, target: 'First'},
        {guard: () => second, target: 'Second'}
      ]}},
      First: {}, Second: {}
    }
  };
}

let cases = 0;
for (const line of fs.readFileSync('machine.txt', 'utf8').trim().split('\n')) {
  const [mask, left, right, exit] = line.split(' ');
  assert.equal(+mask, cases / 2);
  const bit = i => Boolean(+mask & (1 << i));
  const a = region(bit(1), bit(2));
  const b = region(bit(3), bit(4));
  for (const states of [{a, b}, {b, a}]) {
    const machine = createMachine({
      initial: 'active',
      states: {
        active: {type: 'parallel', states, on: {GO: {guard: () => bit(5), target: 'out'}}},
        out: {}
      }
    });
    const [next] = transition(machine, initialTransition(machine)[0], {type: bit(0) ? 'GO' : 'OTHER'});
    const expected = exit === 'true' ? 'out' : {active: {a: left, b: right}};
    assert.deepEqual(next.value, expected, line + ' ' + Object.keys(states));
    cases++;
  }
}
assert.equal(cases, 128);
console.log('XState matches', cases);
