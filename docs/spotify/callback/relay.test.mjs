// The relay's checks, against the table the app shares (cases.json).
// Run: node --test docs/spotify/callback/relay.test.mjs
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { forward, unitAddress } from "./relay.js";

const cases = JSON.parse(readFileSync(new URL("./cases.json", import.meta.url), "utf8"));
const b64url = (text) => Buffer.from(text, "utf8").toString("base64url");
const state = (address) => b64url(`${cases.nonce}.${address}`);
const good = state("192.168.0.3:8480");

test("accepts a private address with a port", () => {
  for (const [address, expect] of cases.accepted) {
    assert.equal(unitAddress(state(address)), expect, address);
  }
});

test("refuses every other address", () => {
  for (const address of cases.refused_addresses) {
    assert.equal(unitAddress(state(address)), null, address);
  }
});

test("refuses a state not made as the app makes it", () => {
  for (const text of cases.refused_texts) {
    assert.equal(unitAddress(b64url(text)), null, text);
  }
  for (const raw of cases.refused_states) {
    assert.equal(unitAddress(raw), null, raw);
  }
  assert.equal(unitAddress(`${good}A`.repeat(4)), null, "longer than 128");
  assert.equal(unitAddress(null), null);
});

test("forwards a code", () => {
  assert.equal(
    forward(`?code=AQB-x_y.z~1&state=${good}`),
    `http://192.168.0.3:8480/callback?code=AQB-x_y.z~1&state=${good}`,
  );
});

test("forwards an error", () => {
  assert.equal(
    forward(`?error=access_denied&state=${good}`),
    `http://192.168.0.3:8480/callback?error=access_denied&state=${good}`,
  );
});

test("refuses both or neither of code and error", () => {
  assert.equal(forward(`?code=abc&error=access_denied&state=${good}`), null);
  assert.equal(forward(`?state=${good}`), null);
  assert.equal(forward("?code=abc"), null, "no state");
  assert.equal(forward(""), null);
});

test("refuses a bad code or error", () => {
  for (const code of ["", "a b", "a%26state%3Dx", "a<b", "x".repeat(2049)]) {
    assert.equal(forward(`?code=${code}&state=${good}`), null, code.slice(0, 20));
  }
  for (const error of ["", "Access_Denied", "a-b", "x".repeat(65)]) {
    assert.equal(forward(`?error=${error}&state=${good}`), null, error.slice(0, 20));
  }
});

test("passes on only the values it checked", () => {
  const to = new URL(forward(`?code=abc&state=${good}&next=http://evil.example&code2=x`));
  assert.equal(to.origin, "http://192.168.0.3:8480");
  assert.deepEqual([...to.searchParams.keys()], ["code", "state"]);
  assert.equal(forward(`?code=abc&code=def&state=${good}`), null, "a repeated code");
});
