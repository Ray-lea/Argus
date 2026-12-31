# Community language plugins

If a language is missing from **Display language**, look for a community translation in the official Argus discussions. This guide covers trying, updating, and sharing plugins.

## Find a plugin

Click **Browse community plugins** next to **Display language** in the welcome guide or under **Settings → Language and appearance → Language plugins**. The browser opens [Language Plugins in Argus Discussions](https://github.com/Ray-lea/Argus/discussions/categories/language-plugins). The adjacent **Plugin guide** opens this page.

The pinned [guide to sharing and using language plugins](https://github.com/Ray-lea/Argus/discussions/913) is available in English and Chinese. Leave the category filter in the search box and enter the native name or language tag. For example, search for `Nederlands` or `nl-NL` to find Dutch.

Check the supported Argus version and translation coverage. Choose a plugin with a readable fallback language. Argus uses that built-in language for missing translations and important prompts such as granting access or deleting items.

> [!IMPORTANT]
> Community authors maintain their own translations without review by Argus. Download the `.argusplugin` file from a trusted author's release page. Only this text file is needed. Leave installers and scripts unopened.

## Try and keep a translation

When starting from the welcome guide, choose a built-in language first. Finish or skip the guide before adding the plugin.

1. Open **Settings → Language and appearance → Language plugins** and click **Add**.
2. Choose the downloaded `.argusplugin` file.
3. Check the name, author, version, and language against the discussion post. Click **Use**.
4. Review the translation and click **Keep** within 15 seconds.

Press Esc or let the timer expire to restore the previous language. To deactivate a plugin later, click **Stop using** next to it. For deletion or startup problems, see [Language plugins](settings/language-plugins.md).

## Update a plugin and send feedback

Argus stores a local copy. Download the latest file from the original author's release page and click **Add** again. A plugin with the same ID replaces the saved copy. Back up the original file first to keep the older version.

Report translation issues in the original discussion. Include the Argus and plugin versions, where the text appears, its current wording, and a suggested correction. If the plugin lists entries that failed checks or need review, click **Copy check results** and share the relevant entries with the author.

## Share a plugin

To add a missing language, click **Export template** on the **Language plugins** card. Follow [Writing a language plugin](../development/plugins.md) to translate and check the file.

Upload the `.argusplugin` file to a public release page such as GitHub Releases in the plugin repository. Sign in to GitHub and open the [language plugin discussion form](https://github.com/Ray-lea/Argus/discussions/new?category=language-plugins). Include the native name and language tag in the title, for example `[Language plugin] Nederlands (nl-NL)`.

Use the bilingual template to provide the language name and tag, download URL, author, plugin version, tested Argus version, translation coverage, fallback language, and translation license. Find coverage on the **Language plugins** card. Optionally list untranslated areas and feedback channels.

Keep one discussion per plugin. Preserve the ID when releasing a new version and update the download URL, version, and coverage in the original post.
