# Accordance website

The landing page and Markdown documentation in `website/`, styled to match
the client themes. The docs render client-side through `docs/docs.html`, with
a direct-file fallback when JavaScript is off.

## Preview and publish

From the repository root, run `python3 -m http.server 8000 --directory website`
and open `http://localhost:8000`. The packaged site also works when
`index.html` is opened directly from the extracted ZIP.

Run **Package Website** by hand in GitHub Actions and download the
**accordance-website** artifact. Run it on a `v*` tag and it also attaches
`accordance-website.zip` to that release, creating a draft release if none
exists. Tags do not start it.

To package locally, run
`python3 tools/website/package.py /tmp/accordance-website.zip`. Add
`--refresh-docs` after editing Markdown to update the offline documentation
preview. Extract the ZIP into the host's public directory with `index.html`
at the root and `assets/` and `docs/` beside it.

The packager fills `licenses.html` from the public files listed in
`tools/website/package.py`. Preview the extracted ZIP to see and search the
complete notices offline. The source template contains the summary credits.

## Checks before publishing

- [ ] Run `python3 -B tools/website/check_guides.py /tmp/accordance-website.zip`
  with Google Chrome installed. Regular CI also packages the site and checks
  the offline bundle, navigation, guide headings and tables.
- [ ] Check the preview labels and direct asset URLs in `index.html` against
  the intended GitHub release. Verify the matching Docker tag and confirm
  which configuration changes have shipped.
- [ ] Verify the ZIP on the production static host.
- [ ] Update the Windows preview warning when the installer is signed.
