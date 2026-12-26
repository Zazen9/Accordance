"use strict";

const content = document.querySelector("#doc-content");
const categoryLabel = document.querySelector("#doc-category");
const navigation = document.querySelector("#nav-container");
const menu = document.querySelector("#docs-menu");
const pagination = document.querySelector("#doc-pagination");
const outline = document.querySelector("#doc-outline");
const outlineLinks = document.querySelector("#outline-links");
const compact = matchMedia("(max-width: 700px)");
let pages = [];
let currentPage;
let request;

function element(tag, text) {
    const node = document.createElement(tag);
    if (text !== undefined) node.textContent = text;
    return node;
}

function pageUrl(path) {
    return path === "index.md" ? "docs.html" : "docs.html?page=" + encodeURIComponent(path);
}

function makeLink(text, href) {
    const link = element("a", text);
    link.href = href;
    return link;
}

// Offline guides may link back to this viewer, never to arbitrary local files.
function guideHref(href) {
    const url = new URL(href, location.href);
    if (["https:", "http:"].includes(url.protocol)) return url.href;
    if (location.protocol === "file:" && url.protocol === "file:" &&
        url.host === location.host && url.pathname === location.pathname &&
        pages.some(page => page.page === (url.searchParams.get("page") || "index.md"))) {
        return url.href;
    }
}

function inline(text) {
    const fragment = document.createDocumentFragment();
    const pattern = /`([^`]+)`|\*\*([^*]+)\*\*|\[([^\]]+)\]\(([^)]+)\)/g;
    let offset = 0;
    for (const match of text.matchAll(pattern)) {
        fragment.append(text.slice(offset, match.index));
        const [, code, strong, label, href] = match;
        if (code !== undefined) fragment.append(element("code", code));
        else if (strong !== undefined) fragment.append(element("strong", strong));
        else {
            let safeHref;
            try {
                safeHref = guideHref(href);
            } catch {
                // A malformed link still displays its label.
            }
            fragment.append(safeHref ? makeLink(label, safeHref) : label);
        }
        offset = match.index + match[0].length;
    }
    fragment.append(text.slice(offset));
    return fragment;
}

// The setup guides use simple pipe tables with a header and a separator row.
function tableCells(line) {
    return line.slice(1, -1).split("|").map(cell => cell.trim());
}

function render(markdown) {
    const fragment = document.createDocumentFragment();
    const outputHeadings = [];
    const ids = new Set();
    const lines = markdown.split(/\r?\n/);
    const listItem = /^(?:([-*])|(\d+)\.) (.+)$/;
    const special = /^(?:# |## |### |```|[-*] |\d+\. |> )/;

    for (let index = 0; index < lines.length;) {
        const line = lines[index++];
        if (!line.trim()) continue;
        if (/^\|.*\|$/.test(line) && /^\|(?:\s*---+\s*\|)+$/.test(lines[index])) {
            const table = element("table");
            const header = table.createTHead().insertRow();
            for (const label of tableCells(line)) {
                const cell = element("th");
                cell.scope = "col";
                cell.append(inline(label));
                header.append(cell);
            }
            index++;
            const body = table.createTBody();
            while (/^\|.*\|$/.test(lines[index])) {
                const row = body.insertRow();
                for (const value of tableCells(lines[index++])) row.insertCell().append(inline(value));
            }
            fragment.append(table);
            continue;
        }
        if (line.startsWith("```")) {
            const code = [];
            while (index < lines.length && !lines[index].startsWith("```")) code.push(lines[index++]);
            index++;
            const pre = element("pre");
            pre.tabIndex = 0;
            pre.append(element("code", code.join("\n")));
            fragment.append(pre);
            continue;
        }
        const heading = line.match(/^(#{1,3}) (.+)$/);
        if (heading) {
            const node = element("h" + heading[1].length);
            node.append(inline(heading[2]));
            if (heading[1].length > 1) {
                const slug = node.textContent.toLowerCase().replace(/['’]/g, "").replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "") || "section";
                let id = slug;
                for (let suffix = 2; ids.has(id); suffix++) id = slug + "-" + suffix;
                ids.add(id);
                node.id = id;
                outputHeadings.push(node);
            }
            fragment.append(node);
            continue;
        }
        const firstItem = line.match(listItem);
        if (firstItem) {
            const ordered = firstItem[2] !== undefined;
            const list = element(ordered ? "ol" : "ul");
            if (ordered) list.start = Number(firstItem[2]);
            let item = firstItem;
            while (item) {
                const li = element("li");
                li.append(inline(item[3]));
                list.append(li);
                const next = lines[index]?.match(listItem);
                item = next && (next[2] !== undefined) === ordered ? next : undefined;
                if (item) index++;
            }
            fragment.append(list);
            continue;
        }
        const paragraph = element(line.startsWith("> ") ? "blockquote" : "p");
        const text = [line.replace(/^> /, "")];
        while (index < lines.length && lines[index].trim() && !special.test(lines[index])) {
            text.push(lines[index++]);
        }
        paragraph.append(inline(text.join(" ")));
        fragment.append(paragraph);
    }

    return {fragment, headings: outputHeadings};
}

function buildNavigation(groups) {
    for (const group of Object.values(groups)) {
        const section = element("section");
        section.className = "docs-nav-group";
        const title = element("h2", group.title);
        const list = element("ul");
        for (const item of group.items) {
            const page = {...item, category: group.title, link: makeLink(item.title, pageUrl(item.page))};
            pages.push(page);
            const li = element("li");
            li.append(page.link);
            list.append(li);
        }
        section.append(title, list);
        navigation.append(section);
    }
}

function showLinks(page, headings) {
    for (const entry of pages) {
        if (entry === page) entry.link.setAttribute("aria-current", "page");
        else entry.link.removeAttribute("aria-current");
    }
    categoryLabel.textContent = page.category;
    outline.hidden = headings.length === 0;
    outlineLinks.replaceChildren(...headings.map(heading => {
        const item = element("li");
        if (heading.tagName === "H3") item.className = "subheading";
        item.append(makeLink(heading.textContent, "#" + heading.id));
        return item;
    }));
    pagination.replaceChildren();
    const index = pages.indexOf(page);
    for (const [adjacent, relation, label] of [
        [pages[index - 1], "prev", "Previous guide"],
        [pages[index + 1], "next", "Next guide"],
    ]) {
        if (!adjacent) continue;
        const link = makeLink(adjacent.title, pageUrl(adjacent.page));
        link.rel = relation;
        link.prepend(element("span", label));
        pagination.append(link);
    }
}

function goToHash() {
    const hash = location.hash.slice(1);
    if (hash) document.getElementById(hash)?.scrollIntoView({behavior: "instant"});
}

async function loadGuide(path, signal) {
    if (location.protocol !== "file:") {
        try {
            const response = await fetch(path, {signal});
            if (response.ok) {
                const text = await response.text();
                if (text.startsWith("# ")) return text;
            }
        } catch (error) {
            if (signal.aborted) throw error;
        }
    }
    const guide = window.accordanceDocs?.guides[path];
    if (typeof guide !== "string") throw new Error("Could not load document");
    return guide;
}

async function loadIndex() {
    if (location.protocol !== "file:") {
        try {
            const response = await fetch("docs.json");
            if (response.ok) return await response.json();
        } catch {
            // The packed index is also available on basic static hosts.
        }
    }
    const index = window.accordanceDocs?.index;
    if (!index) throw new Error("Could not load navigation");
    return index;
}

async function loadPage({focus = false} = {}) {
    const path = new URLSearchParams(location.search).get("page") || "index.md";
    if (currentPage?.page === path && !request) {
        goToHash();
        return;
    }
    request?.abort();
    const controller = new AbortController();
    request = controller;
    currentPage = undefined;
    content.setAttribute("aria-busy", "true");
    content.replaceChildren(element("p", "Loading documentation…"));
    categoryLabel.textContent = "";
    outline.hidden = true;
    pagination.replaceChildren();
    for (const entry of pages) entry.link.removeAttribute("aria-current");
    try {
        const page = pages.find(entry => entry.page === path);
        if (!page) throw new Error("Page not found");
        const {fragment, headings} = render(await loadGuide(page.page, controller.signal));
        if (controller.signal.aborted) return;
        content.replaceChildren(fragment);
        document.title = (content.querySelector("h1")?.textContent || page.title) + " | Accordance";
        showLinks(page, headings);
        currentPage = page;
        if (focus) {
            if (compact.matches) menu.open = false;
            window.scrollTo({top: 0, behavior: "instant"});
            content.focus({preventScroll: true});
        }
        goToHash();
    } catch (error) {
        if (controller.signal.aborted) return;
        showError("This guide could not be opened. Choose a guide from the sidebar or return to the documentation home.");
    } finally {
        if (!controller.signal.aborted) {
            request = undefined;
            content.removeAttribute("aria-busy");
        }
    }
}

function showError(message) {
    const paragraph = element("p", message + " ");
    paragraph.append(makeLink("Documentation home", "docs.html"));
    content.replaceChildren(element("h1", "Documentation unavailable"), paragraph);
    document.title = "Documentation unavailable | Accordance";
    content.removeAttribute("aria-busy");
}

function syncMenu() {
    menu.open = !compact.matches;
}

async function start() {
    try {
        buildNavigation(await loadIndex());
        syncMenu();
        compact.addEventListener("change", syncMenu);
        window.addEventListener("popstate", () => loadPage());
        document.addEventListener("click", event => {
            const link = event.target.closest("a[href]");
            if (!link || event.button !== 0 || event.ctrlKey || event.metaKey || event.shiftKey || event.altKey) return;
            const url = new URL(link.href);
            if (location.protocol === "file:" || url.origin !== location.origin || url.pathname !== location.pathname || url.hash) return;
            event.preventDefault();
            if (url.href !== location.href) history.pushState(null, "", url);
            loadPage({focus: true});
        });
        await loadPage();
    } catch {
        showError("The documentation files could not be loaded. Extract the entire website ZIP, including the docs folder, or open the site from its HTTP address.");
    }
}

start();
