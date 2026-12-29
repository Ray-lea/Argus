// Both the publisher and the Workers use this closed set of release paths.
export const dl = "https://dl.argustask.com";
export const site = "https://argustask.com";
export const github = "https://github.com/Ray-lea/Argus";
export const feed = "https://update.argustask.com";
export const day = 86_400_000;
export const versionPattern =
  /^(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)(?:-[0-9a-z]+(?:[.-][0-9a-z]+)*)?$/i;
const packagePath = /^\/v([^/]+)\/Argus_\1_(x64|arm64)(-setup)?\.exe$/;
export const isPackage = (path) => {
  const match = packagePath.exec(path);
  return !!match && versionPattern.test(match[1]);
};
export const versionOf = (path) => path.split("/")[1].slice(1);
export const keyOf = ({ path, sha256 }) => "packages/" + sha256 + path;
export const latestPath = (path) => "/latest/" + path.split("/")[2].replace(versionOf(path) + "_", "");

export function validateCatalog(data) {
  if (
    !data ||
    data.format !== 1 ||
    !Array.isArray(data.files) ||
    !Array.isArray(data.withdrawn) ||
    ![data.stable, data.beta, ...data.withdrawn].every((v) => typeof v === "string" && versionPattern.test(v))
  )
    throw Error("Invalid channel catalog");
  const active = new Set([data.stable, data.beta]);
  const paths = new Set();
  for (const file of data.files) {
    if (
      !isPackage(file.path) ||
      paths.has(file.path) ||
      !/^[0-9a-f]{64}$/.test(file.sha256) ||
      !Number.isSafeInteger(file.size) ||
      file.size <= 0 ||
      data.withdrawn.includes(versionOf(file.path)) ||
      (active.has(versionOf(file.path)) ? file.until !== undefined : !Number.isSafeInteger(file.until))
    )
      throw Error("Invalid package record");
    paths.add(file.path);
  }
  for (const version of active) {
    const base = "/v" + version + "/Argus_" + version;
    if (
      !paths.has(base + "_x64-setup.exe") ||
      !paths.has(base + "_x64.exe") ||
      paths.has(base + "_arm64.exe") !== paths.has(base + "_arm64-setup.exe")
    )
      throw Error("Incomplete channel");
  }
  return data;
}

export function nextCatalog(release, previous, withdrawn, now) {
  const { version: stable, beta } = release;
  const files = release.downloads.flatMap((item) =>
    Object.values(item.files).map((file) => ({
      path: new URL(file.url).pathname,
      size: file.size,
      sha256: file.sha256,
    })),
  );
  for (const old of previous ? validateCatalog(previous).files : []) {
    const current = files.find((f) => f.path === old.path);
    if (current && (current.sha256 !== old.sha256 || current.size !== old.size))
      throw Error("A published file changed in place: " + old.path);
    const version = versionOf(old.path);
    if ([stable, beta, ...withdrawn].includes(version)) continue;
    const until = old.until ?? now + day;
    if (until > now) files.push({ ...old, until });
  }
  return validateCatalog({ format: 1, stable, beta, files, withdrawn });
}

// Only the package prefix is ours. A just-staged upload may belong to a
// publisher still verifying a candidate. Never delete it during the rollout.
export async function prunePackages(bucket, catalog, now) {
  validateCatalog(catalog);
  const keep = new Set(catalog.files.filter((f) => !f.until || now < f.until).map(keyOf));
  let cursor;
  do {
    const page = await bucket.list({ prefix: "packages/", cursor, limit: 100 });
    const expired = page.objects.filter(({ key, uploaded }) => {
      const match = /^packages\/[a-f0-9]{64}(\/.*)$/.exec(key);
      if (!match || keep.has(key)) return false;
      const path = match[1];
      return (
        isPackage(path) && (catalog.withdrawn.includes(versionOf(path)) || now - uploaded.getTime() >= day)
      );
    });
    if (expired.length) await bucket.delete(expired.map((o) => o.key));
    cursor = page.truncated ? page.cursor : undefined;
  } while (cursor);
}
