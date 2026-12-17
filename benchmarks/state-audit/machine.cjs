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

let traces = 0;
for (const line of fs.readFileSync('traces.txt', 'utf8').trim().split('\n')) {
  const [config, eventMask, expectedLeft, expectedRight, expectedExit] = line.split(' ');
  const bit = i => Boolean(+config & (1 << i));
  for (const states of [
    {a: region(bit(0), bit(1)), b: region(bit(2), bit(3))},
    {b: region(bit(2), bit(3)), a: region(bit(0), bit(1))}
  ]) {
    const machine = createMachine({
      initial: 'active',
      states: {
        active: {type: 'parallel', states, on: {GO: {guard: () => bit(4), target: 'out'}}},
        out: {}
      }
    });
    let snapshot = initialTransition(machine)[0];
    for (let step = 0; step < 3; step++) {
      const [next] = transition(machine, snapshot, {
        type: (+eventMask & (1 << step)) ? 'GO' : 'OTHER'
      });
      snapshot = next;
    }
    const expected = expectedExit === 'true'
      ? 'out'
      : {active: {a: expectedLeft, b: expectedRight}};
    assert.deepEqual(snapshot.value, expected, line + ' order=' + Object.keys(states));
    traces++;
  }
}
assert.equal(traces, 1024);
console.log('XState three-event traces match', traces);
