// Which texts a language plugin's translations have no effect on, and which
// are lists of words (resources/plugin-policy.json). The application reads the
// same file: crates/argus-view-logic/src/plugins.rs.

/** Whether `entry`, a group ("installer."), covers `key`. */
export function covers(entry, key) {
  return entry.endsWith(".") && key.startsWith(entry);
}

/** What is wrong with the policy for the catalogs' `keys`. */
export function policyErrors(policy, keys) {
  const all = [...keys];
  const errors = [];
  const seen = new Set();
  for (const entry of policy.noEffect) {
    if (seen.has(entry)) errors.push(`${entry} is listed twice`);
    seen.add(entry);
    if (!entry.endsWith(".")) errors.push(`${entry} is not a group: end it in "."`);
    else if (!all.some((key) => covers(entry, key))) errors.push(`${entry} matches no catalog key`);
  }
  for (const key of policy.sameWordCount) if (!all.includes(key)) errors.push(`${key} matches no catalog key`);
  return errors;
}
