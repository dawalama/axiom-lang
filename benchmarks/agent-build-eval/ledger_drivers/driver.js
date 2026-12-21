const {step}=require('./solution.js');
const ordered=m=>[...m].sort(([a],[b])=>a-b);
for(const line of require('fs').readFileSync(0,'utf8').trimEnd().split('\n')){
    let s={accounts:new Map(),entries:new Map(),marks:new Map(),error:0};
    const history=[];
    for(const args of JSON.parse(line)){
        s=step(s,...args);
        const accounts=ordered(s.accounts).map(([i,v])=>[i,...v]);
        const entries=ordered(s.entries).map(([i,v])=>{
            if(i!==v[0])throw Error('entry key');
            return [...v];
        });
        history.push([s.error,accounts,entries]);
    }
    console.log(JSON.stringify(history));
}
