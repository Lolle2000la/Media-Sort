---
name: media-sort-website-and-docs
description: Maintaining website/ (Astro/Starlight), demo video rendering, canonical repo transform, locale files, and GUI settings doc rules.
---

# Media Sort Website & Documentation Maintenance

> Moved verbatim from root `AGENTS.md`. See root `AGENTS.md` for the full index of companion skills.

## Maintaining documentation

### AGENTS.md
When you add a new module, dependency, build step, architectural decision, or test infrastructure, update this file. When you change how an existing system works (e.g., the video pipeline, settings persistence, media type detection), update the relevant section.

### Help pages (`docs/`)
Removed with the Rust rewrite. The old Jekyll tree documented the v1.x/v2.x WPF UI (MSI installers, Microsoft Store links, .NET 3.1 / WiX build prerequisites) and is superseded by `website/`.

### Documentation website (`website/`)
The `website/` directory is the GitHub Pages site at `mediasort.app`, deployed by `.github/workflows/deploy-demos-website.yml` through the GitHub Pages Actions deployment (Pages artifact + `actions/deploy-pages`); the `gh-pages` branch is no longer part of the publish path. The demo videos are rendered one flow per runner and cached on the sources that determine them, so an unchanged run skips rendering entirely. The custom domain is declared in `website/public/CNAME`. When adding or updating docs content, work in this directory. The dev server runs with `astro dev --background`.
To render all automated demo videos (headless iced simulation) to the public assets directory for deployment, run `npm run render-demos` from the `website/` directory. Output videos are saved in `website/public/demos/`. A local render needs a Japanese-capable system font (`sudo apt install fonts-noto-cjk` on Debian/Ubuntu) or the `ja` videos come out as tofu boxes; on Linux, `scripts/check-render-fonts.sh` verifies that.

**Repository identity is resolved from its ID, never hardcoded.** The project was renamed Image-Sort → Media-Sort, and a future rename or transfer would change `owner/name` again (GitHub permanently redirects a renamed repository, but does not resolve a not-yet-existing one). `website/src/config.ts` holds the stable numeric `repoId` and resolves the current `owner/name` from it at build time via `gh api /repositories/<id>`, falling back to the current name when `gh` is unavailable (a plain `astro dev` must still render). Components and `astro.config.mjs` use the resolved `repoFull`/`repoUrl`. Docs content is written against the canonical name `Lolle2000la/Media-Sort`; `website/src/vite-canonical-repo.mjs` — wired as a `vite` pre-transform in `astro.config.mjs` — rewrites it in `.md`/`.mdx` sources to the resolved name, so link targets, visible link text and `git clone` snippets (including the bare `cd <repo>` line) all track the real name, and it is an identity mapping now that the rename has landed. It is a source transform rather than a remark/rehype plugin because Astro 7 requires `@astrojs/markdown-remark` for those, which would switch the whole site onto the legacy markdown pipeline.

**CRITICAL REQUIREMENT:**
- **GUI Setting Changes**: If you create, change, or remove settings from the user interface, you **must** update the Application Settings page (`website/src/content/docs/*/config/settings.mdx`) in all languages.
- **Schema Changes**: If any configuration schema/TOML keys are added, updated, or removed, you **must** update the Configuration File page (`website/src/content/docs/*/advanced/config-file.mdx`) in all languages.

### Locale files
When you add user-facing strings, add entries to all three locale files (`resources/locale/{en,de,ja}/main.ftl`). The build script detects changes automatically.**
