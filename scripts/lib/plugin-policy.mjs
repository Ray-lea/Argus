// Which texts a language plugin may translate (resources/plugin-policy.json).
// The application reads the same file: crates/argus-view-logic/src/plugins.rs.
const PLURAL_FORM = /\.(?:zero|one|two|few|many|other)$/;

/** Whether `entry` covers `key`: a group ("tasks.") covers what is in it, a key covers itself and its plural forms. */
export function covers(entry, key) {
  return entry.endsWith(".") ? key.startsWith(entry) : key === entry || key.replace(PLURAL_FORM, "") === entry;
}

/** "protected", "open", or null when no entry covers the key. The longest entry decides. */
export function classify(policy, key) {
  let found = null;
  let length = -1;
  for (const [kind, entries] of [["open", policy.open], ["protected", Object.values(policy.protected).flat()]]) {
    for (const entry of entries) {
      if (entry.length > length && covers(entry, key)) {
        found = kind;
        length = entry.length;
      }
    }
  }
  return found;
}

/** What is wrong with the policy for the catalogs' `keys`. */
export function policyErrors(policy, keys) {
  const all = [...keys];
  const entries = [...policy.open, ...Object.values(policy.protected).flat()];
  const errors = [];
  const seen = new Set();
  for (const entry of entries) {
    if (seen.has(entry)) errors.push(`${entry} is listed twice`);
    seen.add(entry);
    if (!all.some((key) => covers(entry, key))) errors.push(`${entry} matches no catalog key`);
  }
  for (const key of policy.sameWordCount) if (!all.includes(key)) errors.push(`${key} matches no catalog key`);
  for (const key of all) {
    if (classify(policy, key) === null) errors.push(`${key} is not classified: add it (or its group, ending in ".") to "open" if a language plugin may translate it, otherwise to "protected"`);
  }
  return errors;
}
