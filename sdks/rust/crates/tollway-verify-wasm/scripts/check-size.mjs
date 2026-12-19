import fs from "node:fs";
import path from "node:path";

const dir = process.argv[2];
if (!dir) {
  console.error("usage: check-size.mjs <pkg-dir>");
  process.exit(2);
}
const budget = Number(process.env.WASM_SIZE_BUDGET_BYTES ?? 262144);
const files = fs.existsSync(dir)
  ? fs.readdirSync(dir).filter((name) => name.endsWith(".wasm"))
  : [];
if (files.length === 0) {
  console.error(`no .wasm file found in ${dir}`);
  process.exit(1);
}
for (const file of files) {
  const full = path.join(dir, file);
  const size = fs.statSync(full).size;
  console.log(`${full}: ${size} bytes (budget ${budget})`);
  if (size > budget) {
    console.error(`size budget exceeded for ${full}`);
    process.exit(1);
  }
}
