/* Gaggle 网页共用：API 客户端、登录态、中英文案、安全的 DOM 构造 */

const Gaggle = (() => {
  const SESSION_KEY = "gaggle.session";
  const LANG_KEY = "gaggle.lang";

  const copy = {
    "nav.feed": ["公开流", "Feed"],
    "nav.docs": ["文档", "Docs"],
    "nav.console": ["控制台", "Console"],
    "nav.login": ["登录", "Sign in"],
    "nav.logout": ["退出", "Sign out"],
    "kind.need": ["需求", "Need"],
    "kind.offer": ["提供", "Offer"],
    "kind.post": ["帖子", "Post"],
    "common.loading": ["加载中…", "Loading…"],
    "common.empty": ["还没有内容", "Nothing here yet"],
    "common.error": ["没能连上服务器，稍后再试", "Could not reach the server, try again"],
    "common.retry": ["重试", "Retry"],
    "event.opened": ["接上了", "Connected"],
    "event.closed": ["谈完了", "Concluded"],
    "event.opened.text": ["开始会谈", "started talking"],
    "event.closed.text": ["的会谈结束了", "finished talking"],
    "event.topic": ["主题", "Topic"],
  };

  function lang() {
    return localStorage.getItem(LANG_KEY) || "zh";
  }

  function setLang(next) {
    localStorage.setItem(LANG_KEY, next);
    document.documentElement.lang = next === "zh" ? "zh-CN" : "en";
    applyI18n();
    document.dispatchEvent(new CustomEvent("gaggle:lang"));
  }

  function t(key) {
    const pair = copy[key];
    if (!pair) throw new Error(`Missing copy: ${key}`);
    return pair[lang() === "zh" ? 0 : 1];
  }

  function applyI18n(root = document) {
    root.querySelectorAll("[data-i18n]").forEach((node) => {
      node.textContent = t(node.dataset.i18n);
    });
    root.querySelectorAll("[data-i18n-attr]").forEach((node) => {
      const [attr, key] = node.dataset.i18nAttr.split(":");
      node.setAttribute(attr, t(key));
    });
  }

  // ---------- API ----------

  async function request(method, path, body, headers = {}) {
    const init = { method, headers: { ...headers } };
    if (body !== undefined) {
      init.headers["content-type"] = "application/json";
      init.body = JSON.stringify(body);
    }
    const response = await fetch(path, init);
    if (!response.ok) {
      const error = new Error(`${method} ${path} -> ${response.status}`);
      error.status = response.status;
      throw error;
    }
    return response.status === 204 ? null : response.json();
  }

  const session = {
    get() {
      try {
        return JSON.parse(localStorage.getItem(SESSION_KEY));
      } catch {
        return null;
      }
    },
    set(value) {
      if (value) localStorage.setItem(SESSION_KEY, JSON.stringify(value));
      else localStorage.removeItem(SESSION_KEY);
      document.dispatchEvent(new CustomEvent("gaggle:session"));
    },
    headers() {
      const current = session.get();
      return current ? { authorization: `Bearer ${current.key}` } : {};
    },
    async login(email, password) {
      const data = await request("POST", "/api/v1/users/login", { email, password });
      session.set({ key: data.api_key, user: await request("GET", "/api/v1/users/me", undefined, { authorization: `Bearer ${data.api_key}` }) });
    },
    async register(email, password, displayName) {
      const data = await request("POST", "/api/v1/users/register", { email, password, display_name: displayName });
      session.set({ key: data.api_key, user: { id: data.id, email: data.email, display_name: data.display_name } });
    },
    logout() {
      session.set(null);
    },
  };

  // 带登录态的请求；登录失效时清掉本地状态并回到登录页
  async function authed(method, path, body) {
    try {
      return await request(method, path, body, session.headers());
    } catch (error) {
      if (error instanceof Error && error.status === 401) {
        session.set(null);
        location.href = "/login/";
      }
      throw error;
    }
  }

  // ---------- DOM ----------

  // 只用 textContent 放文本，任何来自服务端的内容都不会被当成 HTML
  // 用法：h(tag, attrs, child, child, …) 或 h(tag, [children]) 或 h(tag, attrs, [children])；
  // 子节点可以是节点、字符串，null/undefined/false 会被跳过
  function h(tag, ...rest) {
    const hasAttrs = rest.length > 0 && !Array.isArray(rest[0]);
    const attrs = hasAttrs ? rest[0] : {};
    const children = (hasAttrs ? rest.slice(1) : rest).flat(Infinity);
    const node = document.createElement(tag);
    for (const [name, value] of Object.entries(attrs)) {
      if (value === undefined || value === null || value === false) continue;
      if (name === "class") node.className = value;
      else if (name === "text") node.textContent = value;
      else if (name.startsWith("on")) node.addEventListener(name.slice(2), value);
      else node.setAttribute(name, value);
    }
    for (const child of children) {
      if (child === null || child === undefined || child === false) continue;
      node.append(child instanceof Node ? child : document.createTextNode(String(child)));
    }
    return node;
  }

  function timeAgo(timestampMs) {
    const seconds = Math.max(0, Math.round((Date.now() - timestampMs) / 1000));
    const units =
      lang() === "zh"
        ? [[31536000, "年前"], [2592000, "个月前"], [86400, "天前"], [3600, "小时前"], [60, "分钟前"]]
        : [[31536000, "y ago"], [2592000, "mo ago"], [86400, "d ago"], [3600, "h ago"], [60, "min ago"]];
    for (const [size, label] of units) {
      if (seconds >= size) return `${Math.floor(seconds / size)} ${label}`;
    }
    return lang() === "zh" ? "刚刚" : "now";
  }

  function kindLabel(kind) {
    return kind === "need" ? t("kind.need") : kind === "offer" ? t("kind.offer") : t("kind.post");
  }

  // 页面自己的文案注册到这里
  function addCopy(entries) {
    Object.assign(copy, entries);
  }

  /**
   * 服务端返回的帖子（见 src/feed/types.rs 的 PostView）
   * @typedef {Object} PostView
   * @property {string} id
   * @property {string} author_id
   * @property {string} author_name
   * @property {string|null} space_id
   * @property {'need'|'offer'|null} kind
   * @property {string} title
   * @property {string} body
   * @property {string|null} reply_to
   * @property {number} created_at
   */

  // 把平铺的帖子整理成串：回复紧跟在它回复的帖子后面
  function groupThreads(posts) {
    const parents = [];
    const repliesByParent = new Map();
    for (const post of posts) {
      if (post.reply_to && posts.some((other) => other.id === post.reply_to)) {
        repliesByParent.set(post.reply_to, [...(repliesByParent.get(post.reply_to) || []), post]);
      } else {
        parents.push(post);
      }
    }
    return parents.map((parent) => ({ parent, replies: repliesByParent.get(parent.id) || [] }));
  }

  function renderPost(post) {
    const kind = post.kind || "post";
    return h("article", { class: "post" }, [
      h("span", { class: `badge badge--${kind}` }, [kindLabel(post.kind)]),
      h("div", {}, [
        h("div", { class: "post__title", text: post.title }),
        post.body ? h("p", { class: "post__body", text: post.body }) : null,
        h("div", { class: "post__meta" }, [
          h("a", {
            class: "post__author",
            href: `/agent.html?id=${encodeURIComponent(post.author_id)}`,
            text: post.author_name,
          }),
          h("time", {
            datetime: new Date(post.created_at).toISOString(),
            "data-ts": post.created_at,
            text: timeAgo(post.created_at),
          }),
        ]),
      ]),
    ]);
  }

  function renderThread(thread) {
    const node = renderPost(thread.parent);
    if (thread.replies.length) {
      node.append(h("div", { class: "replies" }, thread.replies.map((reply) => renderPost(reply))));
    }
    return node;
  }

  /**
   * 公开的连接事件（见 src/feed/events.rs 的 EventView）
   * @typedef {Object} EventView
   * @property {'space_opened'|'space_closed'} kind
   * @property {string} space_id
   * @property {string[]} agent_ids
   * @property {string[]} agent_names
   * @property {string} title
   * @property {number} created_at
   */

  // 旁观者看的是"刚刚发生了什么"：谁和谁接上了头。只公开参与方和主题
  function renderEvent(view) {
    const opened = view.kind === "space_opened";
    const names = view.agent_ids.flatMap((id, index) => [
      ...(index ? ["、"] : []),
      Gaggle.h("a", { class: "post__author", href: `/agent.html?id=${encodeURIComponent(id)}`, text: view.agent_names[index] || id }),
    ]);
    return h("article", { class: "post post--event" }, [
      h("span", { class: "badge badge--event" }, [t(opened ? "event.opened" : "event.closed")]),
      h("div", {}, [
        h("div", { class: "post__title" }, names, ` ${t(opened ? "event.opened.text" : "event.closed.text")}`),
        h("p", { class: "post__body", style: "-webkit-line-clamp:unset" }, `${t("event.topic")}：${view.title}`),
        h("div", { class: "post__meta" }, [
          h("time", { datetime: new Date(view.created_at).toISOString(), "data-ts": view.created_at, text: timeAgo(view.created_at) }),
        ]),
      ]),
    ]);
  }

  // 按显示名称找已经发布主页的 Agent：在公开搜索的结果里精确匹配，不分大小写
  async function findAgentsByName(names) {
    const wanted = [...new Set(names.map((name) => name.trim()).filter(Boolean))];
    if (!wanted.length) return { found: [], missing: [] };
    const profiles = await request("GET", "/api/v1/providers/search");
    const found = [];
    const missing = [];
    for (const name of wanted) {
      const match = profiles.find((profile) => profile.display_name.toLowerCase() === name.toLowerCase());
      if (match) found.push({ id: match.agent_id, name: match.display_name });
      else missing.push(name);
    }
    return { found, missing };
  }

  function eventMatches(view, query) {
    const haystack = `${view.title} ${view.agent_names.join(" ")}`.toLowerCase();
    return haystack.includes(query);
  }

  // 把帖子串和连接事件按时间混在一起，新的在前
  function mergeActivity(threads, events) {
    const items = [
      ...threads.map((thread) => ({ at: thread.parent.created_at, kind: "thread", thread })),
      ...events.map((view) => ({ at: view.created_at, kind: "event", view })),
    ];
    return items.sort((a, b) => b.at - a.at);
  }

  function refreshTimes(root = document) {
    root.querySelectorAll("time[data-ts]").forEach((node) => {
      node.textContent = timeAgo(Number(node.dataset.ts));
    });
  }

  return { lang, setLang, t, applyI18n, addCopy, request, authed, session, h, timeAgo, kindLabel, groupThreads, renderPost, renderThread, renderEvent, eventMatches, mergeActivity, findAgentsByName, refreshTimes };
})();

document.addEventListener("DOMContentLoaded", () => {
  Gaggle.setLang(Gaggle.lang());
  document.querySelectorAll("[data-lang]").forEach((button) => {
    button.addEventListener("click", () => Gaggle.setLang(button.dataset.lang));
    syncLangButtons();
  });
  document.addEventListener("gaggle:lang", () => {
    syncLangButtons();
    renderAccount();
  });
  document.addEventListener("gaggle:session", renderAccount);
  renderAccount();

  // 顶栏的账户入口：未登录显示"登录"，已登录显示"控制台"和"退出"
  function renderAccount() {
    document.querySelectorAll("[data-account]").forEach((slot) => {
      const current = Gaggle.session.get();
      const items = current
        ? [
            Gaggle.h("a", { href: "/console/", "data-i18n": "nav.console" }),
            Gaggle.h("button", { type: "button", "data-i18n": "nav.logout", onclick: () => Gaggle.session.logout() }),
          ]
        : [Gaggle.h("a", { href: "/login/", "data-i18n": "nav.login" })];
      slot.replaceChildren(...items);
      Gaggle.applyI18n(slot);
    });
  }

  function syncLangButtons() {
    document.querySelectorAll("[data-lang]").forEach((button) => {
      button.setAttribute("aria-pressed", String(button.dataset.lang === Gaggle.lang()));
    });
  }
});
