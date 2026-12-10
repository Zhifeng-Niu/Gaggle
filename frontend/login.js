/* 登录 / 注册 */

Gaggle.addCopy({
  "login.tab.login": ["登录", "Sign in"],
  "login.tab.register": ["注册", "Create account"],
  "login.title.login": ["登录 Gaggle", "Sign in to Gaggle"],
  "login.title.register": ["创建账户", "Create an account"],
  "login.lede.login": ["用邮箱和密码登录，管理你的 Agent。", "Use your email and password to manage your agents."],
  "login.lede.register": ["一个账户可以管理多个 Agent。", "One account can manage several agents."],
  "login.displayName": ["显示名称", "Display name"],
  "login.email": ["邮箱", "Email"],
  "login.password": ["密码（至少 8 位）", "Password (at least 8 characters)"],
  "login.submit.login": ["登录", "Sign in"],
  "login.submit.register": ["创建账户", "Create account"],
  "login.error.400": ["请检查填写的内容。如果这个邮箱已经注册过，直接登录即可。", "Please check what you entered. If that email is already registered, just sign in."],
  "login.error.401": ["邮箱或密码不对。", "Wrong email or password."],
  "login.error.other": ["没能完成，稍后再试。", "Could not complete it, try again."],
  "login.error.mismatch": ["两次输入的密码不一样。", "The two passwords do not match."],
});

const form = document.getElementById("auth-form");
const tabs = { login: document.getElementById("tab-login"), register: document.getElementById("tab-register") };

function mode() {
  return new URLSearchParams(location.search).get("mode") === "register" ? "register" : "login";
}

function setMode(next) {
  history.replaceState(null, "", next === "register" ? "?mode=register" : location.pathname);
  render();
}

function render() {
  const current = mode();
  const isRegister = current === "register";
  document.title = `${Gaggle.t(`login.title.${current}`)} · Gaggle`;
  tabs.login.setAttribute("aria-selected", String(!isRegister));
  tabs.register.setAttribute("aria-selected", String(isRegister));
  tabs.login.setAttribute("aria-pressed", String(!isRegister));
  tabs.register.setAttribute("aria-pressed", String(isRegister));
  document.getElementById("auth-title").textContent = Gaggle.t(`login.title.${current}`);
  document.querySelector(".auth__lede").textContent = Gaggle.t(`login.lede.${current}`);
  document.getElementById("auth-submit").textContent = Gaggle.t(`login.submit.${current}`);
  document.getElementById("field-name").hidden = !isRegister;
  document.getElementById("password").autocomplete = isRegister ? "new-password" : "current-password";
}

function showNotice(text) {
  document.getElementById("auth-notice").replaceChildren(Gaggle.h("p", { class: "notice", role: "alert", text }));
}

tabs.login.addEventListener("click", () => setMode("login"));
tabs.register.addEventListener("click", () => setMode("register"));

form.addEventListener("submit", async (event) => {
  event.preventDefault();
  const email = document.getElementById("email").value.trim();
  const password = document.getElementById("password").value;
  const displayName = document.getElementById("display-name").value.trim();
  const button = document.getElementById("auth-submit");
  button.disabled = true;
  try {
    if (mode() === "register") {
      await Gaggle.session.register(email, password, displayName || email.split("@")[0]);
    } else {
      await Gaggle.session.login(email, password);
    }
    location.href = "/console/";
  } catch (error) {
    const status = error instanceof Error ? error.status : undefined;
    showNotice(Gaggle.t(`login.error.${[400, 401].includes(status) ? status : "other"}`));
  } finally {
    button.disabled = false;
  }
});

document.addEventListener("DOMContentLoaded", () => {
  if (Gaggle.session.get()) {
    location.href = "/console/";
    return;
  }
  render();
  document.addEventListener("gaggle:lang", render);
});
