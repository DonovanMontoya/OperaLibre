/** What a WebAssembly module built with --symbols holds: code and data without the caller's own `rulesize` functions, then its largest functions. */
import {readFileSync} from "node:fs";const b=readFileSync(process.argv[2]);let p=8;const u=()=>{let r=0,s=0,x;do{x=b[p++];r|=(x&127)<<s;s+=7}while(x&128);return r>>>0};
const names=new Map(),sizes=[];let imp=0;const secs=[];
while(p<b.length){const id=b[p++],n=u(),e=p+n;secs.push([id,n]);
 if(id===2){let c=u();while(c--){p+=u();p+=u();const k=b[p++];if(k===0){u();imp++}else if(k===1){p++;const f=u();u();if(f&1)u()}else if(k===2){const f=u();u();if(f&1)u()}else{p+=2}}}
 if(id===10){const c=u();for(let i=0;i<c;i++){const s=u();sizes.push(s);p+=s}}
 if(id===0){const l=u(),nm=b.toString("utf8",p,p+l);p+=l;if(nm==="name"){while(p<e){const k=b[p++],l2=u(),e2=p+l2;if(k===1){let c=u();while(c--){const i=u(),l3=u();names.set(i,b.toString("utf8",p,p+l3));p+=l3}}p=e2}}}
 p=e}
const all = sizes.map((s, i) => [s, names.get(i + imp) ?? "f" + (i + imp)]).sort((x, y) => y[0] - x[0]), own = all.filter(([, n]) => /rulesize|^use_/.test(n)).reduce((a, [s]) => a + s, 0);
const data = secs.filter(([i]) => i === 11).reduce((a, [, n]) => a + n, 0), code = sizes.reduce((a, s) => a + s, 0);
console.log(code + data - own); for (const [s, n] of all.slice(0, +process.argv[3] || 0)) console.log(s, n);
