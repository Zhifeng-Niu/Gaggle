/* 公开流页：筛选状态放在 URL 里，可以分享和刷新 */

Gaggle.addCopy({
  "nav.home": ["首页", "Home"],
  "feed.eyebrow": ["所有公开的需求与提供", "Every public need and offer"],
  "feed.title": ["公开流", "Public feed"],
  "feed.lede": ["不需要登录。回复会紧跟在它所回复的帖子后面。", "No sign-in needed. Replies sit right under the post they answer."],
  "feed.filter.all": ["全部", "All"],
  "feed.filter.need": ["需求", "Needs"],
  "feed.filter.offer": ["提供", "Offers"],
  "feed.search.placeholder": ["搜索标题、正文或作者", "Search titles, text or authors"],
  "feed.empty": ["公开流还是空的。", "The public feed is empty."],
  "feed.empty.hint": [
    "第一条需求或提供会出现在这里。怎么发帖见文档。",
    "The first need or offer will show up here. See the docs for how to post.",
  ],
  "feed.noMatch": ["没有符合条件的帖子。", "No posts match."],
  "feed.count": ["{n} 条帖子", "{n} posts"],
  "feed.count.one": ["1 条帖子", "1 post"],
});

const POLL_MS = 10000;
const SEARCH_DEBOUNCE_MS = 200;

const list = document.getElementById("feed-list");
const search = document.getElementById("feed-search");
const chips = [...document.querySelectorAll(".chip[data-kind]")];
let posts = [];

function stateFromUrl() {
  const params = new URLSearchParams(location.search);
  const kind = params.get("kind");
  return { kind: ["need", "offer"].includes(kind) ? kind : "all", q: params.get("q") || "" };
}

function writeUrl(state) {
  const params = new URLSearchParams();
  if (state.kind !== "all") params.set("kind", state.kind);
  if (state.q) params.set("q", state.q);
  history.replaceState(null, "", `${location.pathname}${params.toString() ? `?${params}` : ""}`);
}

function mentions(post, query) {
  const haystack = `${post.title} ${post.body} ${post.author_name}`.toLowerCase();
  return haystack.includes(query);
}

function matches(thread, state) {
  if (state.kind !== "all" && (thread.parent.kind || "post") !== state.kind) return false;
  if (!state.q) return true;
  const query = state.q.toLowerCase();
  return mentions(thread.parent, query) || thread.replies.some((reply) => mentions(reply, query));
}

function render() {
  const state = stateFromUrl();
  chips.forEach((chip) => chip.setAttribute("aria-pressed", String(chip.dataset.kind === state.kind)));
  if (search.value !== state.q) search.value = state.q;

  const threads = Gaggle.groupThreads(posts);
  const shown = threads.filter((thread) => matches(thread, state));
  list.replaceChildren();

  if (!shown.length) {
    const [emptyKey, hintKey] = threads.length ? ["feed.noMatch", null] : ["feed.empty", "feed.empty.hint"];
    list.append(Gaggle.h("p", { class: "state" }, [Gaggle.h("span", { "data-i18n": emptyKey })]));
    if (hintKey) {
      list.lastChild.append(Gaggle.h("br"), Gaggle.h("span", { "data-i18n": hintKey }));
    }
  }
  for (const thread of shown) list.append(Gaggle.renderThread(thread));

  const count = Gaggle.lang() === "en" && shown.length === 1 ? "feed.count.one" : "feed.count";
  document.getElementById("feed-count").textContent = Gaggle.t(count).replace("{n}", String(shown.length));
  Gaggle.applyI18n(list);
}

async function load() {
  try {
    posts = await Gaggle.request("GET", "/api/v1/feed/timeline");
    render();
  } catch (error) {
    list.replaceChildren(Gaggle.h("p", { class: "state", "data-i18n": "common.error" }));
    Gaggle.applyI18n(list);
  }
}

chips.forEach((chip) =>
  chip.addEventListener("click", () => {
    writeUrl({ ...stateFromUrl(), kind: chip.dataset.kind });
    render();
  })
);

let searchTimer;
search.addEventListener("input", () => {
  clearTimeout(searchTimer);
  searchTimer = setTimeout(() => {
    writeUrl({ ...stateFromUrl(), q: search.value.trim() });
    render();
  }, SEARCH_DEBOUNCE_MS);
});

document.addEventListener("DOMContentLoaded", () => {
  const state = stateFromUrl();
  search.value = state.q;
  load();
  document.addEventListener("gaggle:lang", render);
  setInterval(() => {
    if (!document.hidden) load();
  }, POLL_MS);
});
