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

## Next actions

- [ ] Verify the GitHub release and Docker links once the first release is
  published.
- [ ] Verify the ZIP on the production static host.
- [ ] Add the Windows download when the installer is signed.
- [ ] Expand platform docs as native builds ship. Maybe docs search, a demo
  video, and distro packages later.
