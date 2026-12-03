# Accessibility

Sungma should be usable by everyone who runs it, administers it or contributes to it, including people who use a screen reader, a braille display, screen magnification or voice control. For most people that means Author, Sungma's web UI; the services' HTTP responses and command output; the namespace and fact documents; and the documentation.

## Priorities

- **Author, the web UI.** Pages are server-rendered HTML with a language set, a title per page and `main` landmarks. Controls are native buttons, links and a native `details` menu, so they work from the keyboard and announce their role. A control with only an icon has an `aria-label`, and decorative icons are hidden from assistive technology. Focus shows a 2-pixel outline. The dark theme keeps body text and controls above WCAG's 4.5:1 contrast ratio, and nothing is conveyed by color alone.
- **Plain-text output.** The binaries print plain text: no color, no cursor movement, no progress animations.
- **Errors that say what to do.** The services answer with JSON, `{"request_id", "error"}`, and a document error names where it is, such as the relation and column or the line and column, and what was expected, so it can be acted on without seeing anything else.
- **Readable documents.** Namespace and fact documents are JSON, and the specs explain each field in words.
- **Accessible documentation.** The docs are Markdown in the repository, rendered by GitHub, with a logical heading order, descriptive link text, real lists and tables with headers.

Sungma makes no claim of conformance to WCAG or another standard. These priorities are its working goals.

## Contributor expectations

- **Author**
  - Use native HTML elements for controls: `button` for actions, `a` for navigation, `label` for every form field.
  - Give every page a title, a `main` landmark and one `h1`, with headings in order.
  - Give icon-only controls an `aria-label`, and hide decorative images and icons with `aria-hidden="true"` or empty `alt`.
  - Keep the visible focus outline, and keep text at 4.5:1 contrast or more against its background.
  - Never convey meaning by color or position alone.
- **Output and errors**
  - Keep command output plain text, and write error messages that name the input, what was wrong and the expected form.
- **Documentation**
  - Use a logical heading order without skipping levels, and real Markdown lists and tables.
  - Use descriptive link text, never "click here".
  - Describe any image or diagram in text nearby.
- **Review.** Note any change to how Author, output, errors or docs read in the pull request. No automated accessibility checks run in CI today.

## Reporting accessibility issues

If something in Sungma, Author, its output or its docs is hard or impossible for you to use, please tell us. An accessibility report is expertise, not a complaint.

1. Open an issue with the [accessibility issue form](https://github.com/dzong-labs/Sungma/issues/new?template=accessibility.yml).
2. Include, when you can:
   - What you were trying to do, and what got in the way.
   - Where: the page, the command, the error, the file or the doc page.
   - Your operating system, browser or terminal, and assistive technology, with versions.
   - A recording or screenshot, only if you're comfortable sharing one.

You never need to describe a disability or share personal information.

### Severity

The maintainer assigns severity during triage; you don't need to.

- **Critical:** you can't complete a core task, such as signing in to Author or reading a check's result.
- **Serious:** a task is significantly harder, but a workaround exists.
- **Moderate:** an annoyance or an inconsistency.
- **Minor:** little effect on use.

### How we respond

- We reply to every report respectfully and acknowledge the barrier you hit.
- We explain the next steps and any known limitation or dependency involved.
- Where we can, we suggest a workaround while a fix is in progress.
- We post updates on the issue when its status or timeline changes.
- We may ask you to confirm that a fix works before closing the issue.

### Resolution expectations

Targets start when the issue is opened:

- **Critical:** within 30 days.
- **Serious:** within 60 days.
- **Moderate and minor:** within 90 days.

If a target slips, we say why on the issue, share any workaround, and give a new date.

## Ownership and maintenance

The maintainer, Mark Lauter, owns accessibility, as [GOVERNANCE.md](GOVERNANCE.md) describes. That covers triaging reports, tracking known barriers, giving status updates, and keeping this document current.

## Supported environments

- **Author:** current versions of Firefox, Chrome, Edge and Safari, with the screen readers and other assistive technology they support.
- **The binaries:** Linux, in any terminal.
- **The documentation:** GitHub's web interface, in any browser and with any assistive technology that GitHub supports.

## Known limitations

- Author needs JavaScript: signing in and out go through htmx, with no fallback without it.
- Author's Home page has no `h1` and no skip link.
- Copying your subject id gives no confirmation, visible or announced.
- Author has only a dark theme, and its text is in English only.
- The design mockups under `docs/ui` are images of planned pages, read on a design canvas, and aren't described in text.

Please open an accessibility issue if you find another barrier.

## Feedback

Suggestions for this document or for Sungma's accessibility practices are welcome as an issue or a pull request. Report an active barrier through the issue form above.
