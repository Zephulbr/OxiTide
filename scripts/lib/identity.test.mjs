import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import {
  EXE_NAME,
  IDENTITIES,
  PROCESS_NAME,
  getIdentity,
  parseIdentityTables,
} from "./identity.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const IDENTITY_RS = join(HERE, "..", "..", "crates", "oxitide-app", "src", "identity.rs");

const FIELDS = {
  productName: "product_name",
  identifier: "identifier",
  projectDirsName: "project_dirs_name",
  keyringService: "keyring_service",
  remotePort: "remote_port",
  logPrefix: "log_prefix",
  mprisBusSuffix: "mpris_bus_suffix",
};

const rust = parseIdentityTables(readFileSync(IDENTITY_RS, "utf8"));

test("the script tables agree with identity.rs", () => {
  for (const name of ["preview", "release"]) {
    assert.ok(rust[name], `identity.rs has a ${name} table`);
    for (const [scriptField, rustField] of Object.entries(FIELDS)) {
      assert.equal(
        IDENTITIES[name][scriptField],
        rust[name][rustField],
        `${name}.${scriptField} differs from identity.rs's ${rustField}`,
      );
    }
  }
});

test("the two identities share no data root, keyring entry or port", () => {
  assert.notEqual(IDENTITIES.preview.projectDirsName, IDENTITIES.release.projectDirsName);
  assert.notEqual(IDENTITIES.preview.keyringService, IDENTITIES.release.keyringService);
  assert.notEqual(IDENTITIES.preview.remotePort, IDENTITIES.release.remotePort);
  assert.notEqual(IDENTITIES.preview.logPrefix, IDENTITIES.release.logPrefix);
  assert.notEqual(IDENTITIES.preview.productName, IDENTITIES.release.productName);
});

test("a preview derives the preview data root and its subdirectories", () => {
  const id = getIdentity("preview", "C:\\Users\\owner\\AppData\\Roaming");
  assert.equal(id.dataRoot, "C:\\Users\\owner\\AppData\\Roaming\\OxiTide Preview");
  assert.equal(id.configDir, "C:\\Users\\owner\\AppData\\Roaming\\OxiTide Preview\\config");
  assert.equal(id.cacheDir, "C:\\Users\\owner\\AppData\\Roaming\\OxiTide Preview\\config\\cache");
  assert.equal(id.logsDir, "C:\\Users\\owner\\AppData\\Roaming\\OxiTide Preview\\logs");
  assert.equal(id.logPrefix, "oxitide-preview");
  assert.equal(id.remotePort, 47821);
  assert.equal(id.exeName, EXE_NAME);
  assert.equal(id.processName, PROCESS_NAME);
});

test("a release derives the 1.x data root and its subdirectories", () => {
  const id = getIdentity("release", "C:\\Users\\owner\\AppData\\Roaming");
  assert.equal(id.dataRoot, "C:\\Users\\owner\\AppData\\Roaming\\OxiTide");
  assert.equal(id.configDir, "C:\\Users\\owner\\AppData\\Roaming\\OxiTide\\config");
  assert.equal(id.cacheDir, "C:\\Users\\owner\\AppData\\Roaming\\OxiTide\\config\\cache");
  assert.equal(id.logsDir, "C:\\Users\\owner\\AppData\\Roaming\\OxiTide\\logs");
  assert.equal(id.logPrefix, "oxitide");
  assert.equal(id.remotePort, 47820);
});

test("the release root is never what a preview derives", () => {
  const preview = getIdentity("preview", "C:\\Users\\owner\\AppData\\Roaming");
  const release = getIdentity("release", "C:\\Users\\owner\\AppData\\Roaming");
  assert.notEqual(preview.dataRoot.toLowerCase(), release.dataRoot.toLowerCase());
  assert.ok(!preview.dataRoot.toLowerCase().endsWith("\\oxitide"));
});

test("an unknown identity or a missing APPDATA is refused", () => {
  assert.throws(() => getIdentity("nightly", "C:\\Users\\owner\\AppData\\Roaming"), /unknown identity/);
  assert.throws(() => getIdentity("preview", ""), /APPDATA is not set/);
});

test("the parser refuses a source without the tables", () => {
  assert.throws(() => parseIdentityTables("no tables here"), /no PREVIEW table/);
  assert.throws(
    () => parseIdentityTables("pub const PREVIEW: Identity = Identity {\n};\n"),
    /no RELEASE table/,
  );
  assert.throws(() => parseIdentityTables("pub const PREVIEW: Identity = Identity {\n"), /not closed/);
});
