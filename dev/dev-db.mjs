// Local development/test PostgreSQL (real, multi-connection) via embedded-postgres.
// Usage: cd dev && npm install && npm run db     (Ctrl+C to stop)
// URL:   postgres://islamstay:islamstay@127.0.0.1:54329/<db>
import EmbeddedPostgres from "embedded-postgres";
import { existsSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const dir = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", ".devdb");
const pg = new EmbeddedPostgres({ databaseDir: dir, user: "islamstay", password: "islamstay", port: 54329, persistent: true });
const fresh = !existsSync(path.join(dir, "PG_VERSION"));
if (fresh) await pg.initialise();
await pg.start();
for (const name of ["islamstay_app"]) {
  try { await pg.createDatabase(name); } catch { /* exists */ }
}
console.log("Dev Postgres ready on postgres://islamstay:islamstay@127.0.0.1:54329/islamstay_app");
const stop = async () => { await pg.stop(); process.exit(0); };
process.on("SIGINT", stop);
process.on("SIGTERM", stop);
setInterval(() => {}, 1 << 30);
