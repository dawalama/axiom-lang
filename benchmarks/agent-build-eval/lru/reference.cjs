// Load the exact locked package from a separate, non-worker directory.
const {LRUCache} = require(process.argv[2])
const perf = { now: () => 1000 }
const clock = new LRUCache({max:2,ttl:5,ttlResolution:0,perf})
clock.set('a',0)
perf.now = () => 1005
if (clock.get('a') !== 0) throw Error('unexpected TTL boundary')
perf.now = () => 1006
if (clock.get('a') !== undefined) throw Error('unexpected expiry')
for (const [max, ops] of JSON.parse(require('fs').readFileSync(0,'utf8'))) {
  const c = new LRUCache({max, perf})
  let values = {}, order = []
  const rows = []
  for (const [op,k,v] of ops) {
    const prev = [values,order,max,op,k,v]
    let reply = null
    switch(op) {
      case 1: c.set(k,v); break
      case 2: reply = c.get(k) ?? null; break
      case 3: reply = c.peek(k) ?? null; break
      case 4: reply = Number(c.has(k)); break
      case 5: reply = Number(c.delete(k)); break
      case 6: c.clear(); break
      default: throw Error('unknown op')
    }
    values = Object.fromEntries(c.entries())
    order = Array.from(c.keys()).reverse()
    rows.push([prev,{values,order,reply}])
  }
  console.log(JSON.stringify(rows))
}
