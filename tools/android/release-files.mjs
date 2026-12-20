// What a release folder holds and how its files are checked, shared by the release build
// (build-android.mjs release) and the signing of CI's unsigned release (sign-release.mjs), so
// that both make the same files under the same names.
import crypto from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import { ABIS, run } from "./toolchain.mjs";

const WIN = process.platform === "win32";

/** The certificate every release is signed with (android/RELEASING.md, "The certificate"). */
export const RELEASE_CERT_SHA256 = "c6e30c28ef5af75f9bde5b734376937c6965155eece7b5ad0f49c63b6e91c362";

/** The unsigned release's record of what it was built from (CI's; the signing step reads it). */
export const BUILD_INFO = "build-info.json";

/**
 * What a release build's APK is named for: "universal" only when it holds every ABI of ABIS, else
 * the ABIs it holds, in ABIS's order, joined with "+" (a pull request's check or an emulator builds
 * x86_64 alone). A build missing an ABI is thus never named as the release's APK, the one name
 * attach-release.mjs attaches.
 */
export function apkPart(abis) {
  const unknown = abis.filter((a) => !Object.hasOwn(ABIS, a));
  const held = Object.keys(ABIS).filter((a) => abis.includes(a));
  if (unknown.length || !held.length) {
    throw new Error(`the ABIs ${abis.join(", ") || "(none)"}: each must be one of ${Object.keys(ABIS).join(", ")}`);
  }
  return held.length === Object.keys(ABIS).length ? "universal" : held.join("+");
}

/**
 * The AAB and the APK of a release, in the order they are written: [{ name, kind, part }], where
 * part is "play" for the AAB, else apkPart(abis): "universal" for the full edition's one APK
 * (every ABI's libraries in it; 0.6.0 and 0.6.1 also had one APK per ABI), or the ABIs a build
 * for fewer holds.
 */
export function releasePackages({ versionName, abis, unsigned }) {
  const prefix = `MisterDownloadManager-${versionName}-android`;
  const suffix = unsigned ? "-unsigned" : "";
  const part = apkPart(abis);
  return [
    { name: `${prefix}-play${suffix}.aab`, kind: "aab", part: "play" },
    { name: `${prefix}-${part}${suffix}.apk`, kind: "apk", part },
  ];
}

export function sha256(file) {
  const hash = crypto.createHash("sha256");
  const fd = fs.openSync(file, "r");
  try {
    const buf = Buffer.alloc(1 << 20);
    let n;
    while ((n = fs.readSync(fd, buf, 0, buf.length, null)) > 0) hash.update(buf.subarray(0, n));
  } finally {
    fs.closeSync(fd);
  }
  return hash.digest("hex");
}

/** SHA256SUMS.txt over every other file of the folder; returns its lines. */
export function writeSums(out) {
  const files = fs.readdirSync(out).filter((f) => f !== "SHA256SUMS.txt").sort();
  const sums = files.map((f) => `${sha256(path.join(out, f))}  ${f}`);
  fs.writeFileSync(path.join(out, "SHA256SUMS.txt"), `${sums.join("\n")}\n`);
  return sums;
}

/** SHA256SUMS.txt's lines as { file: sha256 }. */
export function readSums(dir) {
  const sums = {};
  for (const line of fs.readFileSync(path.join(dir, "SHA256SUMS.txt"), "utf8").split(/\r?\n/)) {
    const m = line.match(/^([0-9a-f]{64}) {2}(.+)$/);
    if (m) sums[m[2]] = m[1];
  }
  return sums;
}

/** The certificate's SHA-256 apksigner reads from a signed APK (ok: false if it isn't signed). */
export function apkCert([java, pre], apk) {
  const r = run(java, [...pre, "verify", "--print-certs", "-v", apk], { maxBuffer: 1 << 26 });
  if (!r.ok) return { ok: false, out: r.out };
  const m = r.out.match(/certificate SHA-256 digest: ([0-9a-f]+)/);
  return { ok: true, cert: m?.[1], out: r.out };
}

/** The certificate's SHA-256 a signed AAB (JAR-signed) carries, through the JDK's keytool. */
export function aabCert(jdk, aab) {
  const jarsigner = path.join(jdk.home, "bin", `jarsigner${WIN ? ".exe" : ""}`);
  const v = run(jarsigner, ["-verify", aab], { maxBuffer: 1 << 26 });
  if (!v.ok || !/jar verified/.test(v.out)) return { ok: false, out: v.out };
  const keytool = path.join(jdk.home, "bin", `keytool${WIN ? ".exe" : ""}`);
  const p = run(keytool, ["-printcert", "-jarfile", aab], { maxBuffer: 1 << 26 });
  const m = p.out.match(/SHA256: ([0-9A-F:]+)/);
  return { ok: true, cert: m?.[1].replaceAll(":", "").toLowerCase(), out: v.out };
}

/** Checks each file's signature and that all carry one certificate; returns it. Throws if not. */
export function checkSignatures({ jdk, apksigner }, files) {
  const certs = new Set();
  for (const f of files) {
    const c = f.endsWith(".aab") ? aabCert(jdk, f) : apkCert(apksigner, f);
    if (!c.ok || !c.cert) throw new Error(`${path.basename(f)}: its signature doesn't verify\n${c.out}`);
    certs.add(c.cert);
    console.log(`signed  ${path.basename(f)}  certificate SHA-256 ${c.cert}`);
  }
  if (certs.size !== 1) throw new Error(`the files carry ${certs.size} certificates, not one`);
  return [...certs][0];
}

/**
 * A zip's entries from its central directory: Map name -> { crc, size } (size uncompressed).
 * Enough to compare two archives' contents without unpacking them (APKs and AABs are zips).
 */
export function zipEntries(file) {
  const fd = fs.openSync(file, "r");
  try {
    const total = fs.fstatSync(fd).size;
    const read = (pos, len) => {
      const b = Buffer.alloc(len);
      fs.readSync(fd, b, 0, len, pos);
      return b;
    };
    const tailLen = Math.min(total, 22 + 0xffff);
    const tail = read(total - tailLen, tailLen);
    let e = tail.length - 22;
    while (e >= 0 && tail.readUInt32LE(e) !== 0x06054b50) e--;
    if (e < 0) throw new Error(`${file}: not a zip (no end of central directory)`);
    let count = tail.readUInt16LE(e + 10);
    let cdSize = tail.readUInt32LE(e + 12);
    let cdOffset = tail.readUInt32LE(e + 16);
    if (count === 0xffff || cdSize === 0xffffffff || cdOffset === 0xffffffff) {
      // Zip64: its locator sits just before the end record.
      const loc = e - 20;
      if (loc < 0 || tail.readUInt32LE(loc) !== 0x07064b50) throw new Error(`${file}: zip64 without its locator`);
      const rec = read(Number(tail.readBigUInt64LE(loc + 8)), 56);
      if (rec.readUInt32LE(0) !== 0x06064b50) throw new Error(`${file}: bad zip64 end record`);
      count = Number(rec.readBigUInt64LE(32));
      cdSize = Number(rec.readBigUInt64LE(40));
      cdOffset = Number(rec.readBigUInt64LE(48));
    }
    const cd = read(cdOffset, cdSize);
    const entries = new Map();
    let p = 0;
    for (let i = 0; i < count; i++) {
      if (cd.readUInt32LE(p) !== 0x02014b50) throw new Error(`${file}: bad central directory entry ${i}`);
      const crc = cd.readUInt32LE(p + 16);
      let size = cd.readUInt32LE(p + 24);
      const nameLen = cd.readUInt16LE(p + 28);
      const extraLen = cd.readUInt16LE(p + 30);
      const commentLen = cd.readUInt16LE(p + 32);
      const name = cd.toString("utf8", p + 46, p + 46 + nameLen);
      if (size === 0xffffffff) {
        // The zip64 extra field (0x0001) holds the real size, first.
        let x = p + 46 + nameLen;
        const end = x + extraLen;
        while (x + 4 <= end) {
          const id = cd.readUInt16LE(x);
          const len = cd.readUInt16LE(x + 2);
          if (id === 0x0001) {
            size = Number(cd.readBigUInt64LE(x + 4));
            break;
          }
          x += 4 + len;
        }
      }
      entries.set(name, { crc, size });
      p += 46 + nameLen + extraLen + commentLen;
    }
    return entries;
  } finally {
    fs.closeSync(fd);
  }
}

/**
 * What signing changed in an archive: entries whose contents differ, entries it removed, and
 * entries it added (a JAR signature's META-INF files: jarsigner's on an AAB, v1's on an APK).
 * Signing must change nothing else: APK Signature Scheme v2/v3 leaves every entry as it was.
 */
export function signingChanges(unsigned, signed) {
  const a = zipEntries(unsigned);
  const b = zipEntries(signed);
  const changed = [];
  const removed = [];
  for (const [name, e] of a) {
    const s = b.get(name);
    if (!s) removed.push(name);
    else if (s.crc !== e.crc || s.size !== e.size) changed.push(name);
  }
  const added = [...b.keys()].filter((n) => !a.has(n));
  return { count: a.size, changed, removed, added };
}

/** The ABIs of ABIS an APK lacks lib/<abi>/libmdm.so for; [] when it carries every one. */
export function missingAbis(apk) {
  const entries = zipEntries(apk);
  return Object.keys(ABIS).filter((abi) => !entries.has(`lib/${abi}/libmdm.so`));
}

/** A JAR signature's own files (what jarsigner adds to an AAB, and v1 signing to an APK). */
export function isJarSignatureEntry(name) {
  return name === "META-INF/MANIFEST.MF" || /^META-INF\/[^/]+\.(SF|RSA|DSA|EC)$/.test(name);
}
