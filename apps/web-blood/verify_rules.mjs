/** The app's rules in Blood, compared with the TypeScript they come from.
 * SRC=apps/web/src STUB_API=1 node --experimental-strip-types --import ../ts_hooks.mjs verify_rules.mjs RULEPROBE CALLS|- [CASES] [GROUP...]
 * CALLS is what record_tests.sh wrote: the calls the web app's own tests make. CASES random ones are added for each rule. */
import { writeFileSync } from "node:fs";
import { compared, load, rule, table, used, verify } from "./verify/kit.mjs";
const groups = process.argv.slice(5);
let failed = 0;
for (const g of groups.length ? groups : ["1"]) {
  table.clear();
  await (await import(`./verify/group${g}.mjs`)).default({ rule, load });
  console.log(`group ${g}`);
  failed += await verify();
}
if (process.env.USED) writeFileSync(`${process.env.USED}-${groups.join("-")}.json`, JSON.stringify({ used, compared }));
process.exit(failed ? 1 : 0);
