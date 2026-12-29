# Writing a language plugin

This guide covers creating, checking, and updating a language plugin, its file format, and translation rules. For installation instructions, see [Language plugins](../guide/settings/language-plugins.md).

A language plugin is a text-only JSON file with the extension `.argusplugin`. It cannot contain programs, images, links, or themes.

## Creating a plugin

Start with a template exported from Argus.

1. In **Settings → Language and appearance → Language plugins**, click **Export template**. Use the language tag as the file name, for example `nl-NL.argusplugin`.
2. Open the file in a text editor and fill in `id`, `name`, `authors`, and `license`.
3. Click **Live preview** and select the file. The interface updates after each save. If the file contains an error, Argus keeps the last successful translation and shows the error location on the card.
4. Translate the entries in `texts`. Leave untranslated entries empty to use the fallback language.
5. Click **Stop preview**, then **Add**. Select the file and check it using the same steps as a user installing the plugin.

After adding the plugin, click **Copy check results** to get the keys of rejected translations, entries that need review, and untranslated strings.

Once the checks are complete, use the bilingual template to post in [Language Plugins](https://github.com/Ray-lea/Argus/discussions/categories/language-plugins) in Argus Discussions. For publication and update instructions, see [Share a plugin](../guide/community-language-plugins.md#share-a-plugin).

## Command-line tools

The `argus-plugin` CLI uses the same rules as the app and can check a repository of plugins. Run it from the Argus repository.

```powershell
cargo run -p argus-plugin-cli -- check nl-NL.argusplugin
```

| Command | Purpose |
| --- | --- |
| `new <tag>.argusplugin` | Write a plugin with all translatable strings. Existing files are left intact. |
| `check <file>…` | List rejected, outdated, and untranslated entries |
| `sync [--accept] <file>…` | Update files to match the source text in this release |
| `stats <file>…` | Print one line of statistics per file |

Exit code 0 means all checks passed. Code 1 indicates a file or translation failed validation. Code 2 indicates a usage error.

## Keeping up with releases

After updating Argus, click **Export a copy** next to the plugin or run `argus-plugin sync` on the original file. The updated file includes the following changes.

- New strings have empty translations.
- Obsolete and newly protected strings are removed.
- The English source text is updated. Translations of changed strings retain their previous fingerprints so they still appear in the review list.

Review those translations, run `argus-plugin sync --accept` to update all fingerprints, and increment `version`.

## File format

Use UTF-8 without a BOM. The file can contain up to 8,192 translations and occupy at most 1 MiB. This example shows a complete file.

```json
{
  "argusPlugin": 1,
  "kind": "language",
  "id": "contoso.nl-nl",
  "version": "1.0.0",
  "name": "Nederlands",
  "authors": ["Contoso"],
  "license": "CC0-1.0",
  "catalog": "0.9.2",
  "language": { "tag": "nl-NL", "fallback": "en-US" },
  "texts": {
    "shell.page.processes": ["Processen", "", "Processes"]
  }
}
```

All fields in the table are required. Unknown fields are rejected.

| Field | Contents |
| --- | --- |
| `argusPlugin` | Format version, currently `1` |
| `kind` | Always `language` |
| `id` | Two to four dot-separated segments of lowercase letters, digits, and hyphens. Keep the same ID across releases. |
| `version` | Semantic version of the plugin |
| `name` | Language name in its native script, up to 64 characters |
| `authors` | One to eight authors |
| `license` | License for the translation, preferably an SPDX identifier |
| `catalog` | Argus version used as the translation source |
| `language.tag` | Language tag such as `nl-NL`. Determines plural rules, text direction, fonts, and sort order. |
| `language.fallback` | Built-in language for untranslated and protected text |
| `texts` | Map from keys to entries |

Each entry is an array containing the translation, the source fingerprint, and an optional copy of the English source for reference, in that order. The tools write the fingerprint to detect source changes. An empty fingerprint skips this check.

## Translation rules

Argus skips translations that fail validation and uses the rest. Each reason in the check results corresponds to a rule.

| Reason | Rule |
| --- | --- |
| `placeholders` | Keep all `{name}` placeholders from the English source. Their order may change. |
| `markup` | Keep the source markup, such as `<b>`, and pair the tags correctly |
| `lineBreaks` | Use at most as many line breaks as the English source |
| `tooLong` | Limit the translation to four times the source byte count plus 64, with an absolute limit of 4,096 bytes |
| `address` | Include only URLs, domain names, and email addresses already present in the English source |
| `character` | Omit invisible characters, control characters, and directional controls. Use joiners only in scripts that require them. |
| `identifier` | Preserve file names, command-line options, and registry values from the English source |
| `wordCount` | Keep the same number of words in space-separated lists, such as month names |

Strings with counts follow CLDR cardinal plural rules. Keys end in suffixes such as `.one` and `.other`. The template lists the forms required by the language. Languages with just the `.other` form can also use the unsuffixed key.

## Protected text

Prompts about authorization, ending processes, deletion, running tasks, digital signatures, updates, and clearing data always use built-in text. Templates omit these keys. Argus ignores any translations supplied for them.

`resources/plugin-policy.json` defines which keys are protected. For maintenance instructions, see [Strings that plugins can replace](i18n.md#strings-that-plugins-can-replace).
