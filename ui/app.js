/* global window, document, localStorage, navigator */
(() => {
  "use strict";

  const tauri = window.__TAURI__ || {};
  const invoke = tauri.core && typeof tauri.core.invoke === "function"
    ? tauri.core.invoke.bind(tauri.core)
    : null;
  const listen = tauri.event && typeof tauri.event.listen === "function"
    ? tauri.event.listen.bind(tauri.event)
    : null;

  const SEARCH_KEY = "rutracker-desktop.search.v1";
  const DOWNLOADS_KEY = "rutracker-desktop.downloads.v1";
  const USERNAME_KEY = "rutracker-desktop.username.v1";

  const TOKEN_MAP = {
    primary: "--md-primary",
    onPrimary: "--md-on-primary",
    primaryContainer: "--md-primary-container",
    onPrimaryContainer: "--md-on-primary-container",
    secondary: "--md-secondary",
    onSecondary: "--md-on-secondary",
    secondaryContainer: "--md-secondary-container",
    onSecondaryContainer: "--md-on-secondary-container",
    tertiary: "--md-tertiary",
    onTertiary: "--md-on-tertiary",
    tertiaryContainer: "--md-tertiary-container",
    onTertiaryContainer: "--md-on-tertiary-container",
    error: "--md-error",
    onError: "--md-on-error",
    errorContainer: "--md-error-container",
    onErrorContainer: "--md-on-error-container",
    surface: "--md-surface",
    onSurface: "--md-on-surface",
    surfaceVariant: "--md-surface-variant",
    onSurfaceVariant: "--md-on-surface-variant",
    surfaceDim: "--md-surface-dim",
    surfaceBright: "--md-surface-bright",
    surfaceContainerLowest: "--md-surface-container-lowest",
    surfaceContainerLow: "--md-surface-container-low",
    surfaceContainer: "--md-surface-container",
    surfaceContainerHigh: "--md-surface-container-high",
    surfaceContainerHighest: "--md-surface-container-highest",
    outline: "--md-outline",
    outlineVariant: "--md-outline-variant",
    shadow: "--md-shadow",
    scrim: "--md-scrim",
    inverseSurface: "--md-inverse-surface",
    inverseOnSurface: "--md-inverse-on-surface",
    inversePrimary: "--md-inverse-primary",
    surfaceTint: "--md-surface-tint",
    hover: "--md-hover",
    onHover: "--md-on-hover",
    seed: "--md-seed",
    onSeed: "--md-on-seed",
    success: "--md-success",
    onSuccess: "--md-on-success",
    warning: "--md-warning",
    onWarning: "--md-on-warning",
  };

  const VIEW_META = {
    search: { eyebrow: "RuTracker.org", title: "Поиск раздач", nav: "search" },
    downloads: { eyebrow: "Локальная история", title: "Загрузки", nav: "downloads" },
    settings: { eyebrow: "Приложение", title: "Настройки", nav: "settings" },
    topic: { eyebrow: "RuTracker.org · раздача", title: "Раздача", nav: "search" },
  };

  const SORT_LABELS = {
    date: "По дате",
    seeds: "По сидам",
    leeches: "По личам",
    size: "По размеру",
    downloads: "По скачиваниям",
    title: "По названию",
  };

  const TIME_LABELS = {
    all: "За всё время",
    today: "Сегодня",
    threeDays: "За 3 дня",
    week: "За неделю",
    twoWeeks: "За 2 недели",
    month: "За месяц",
  };

  const KIND_LABELS = {
    torrent: "torrent-файл",
    client: "torrent-клиент",
    magnet: "magnet",
  };

  const state = {
    config: null,
    theme: null,
    session: null,
    categories: [],
    appVersion: "",
    view: "search",
    order: "desc",
    filtersOpen: false,
    searchStatus: "idle",
    search: null,
    searchError: null,
    searchAction: "search",
    topic: null,
    topicId: null,
    topicStatus: "idle",
    topicError: null,
    topicTab: "description",
    files: null,
    filesStatus: "idle",
    filesError: null,
    commentsStatus: "idle",
    commentsError: null,
    downloads: loadDownloads(),
    loginChallenge: null,
    loginBusy: false,
    browserLoginBusy: false,
    settingsBaseline: "",
    themeBusy: false,
  };

  /* ------------------------------------------------------------------ */
  /* Small helpers                                                      */
  /* ------------------------------------------------------------------ */

  const $ = (selector, root = document) => root.querySelector(selector);
  const $$ = (selector, root = document) => Array.from(root.querySelectorAll(selector));

  function clone(value) {
    return value == null ? value : JSON.parse(JSON.stringify(value));
  }

  function escapeHtml(value) {
    return String(value == null ? "" : value)
      .replace(/&/g, "&amp;")
      .replace(/</g, "&lt;")
      .replace(/>/g, "&gt;")
      .replace(/"/g, "&quot;")
      .replace(/'/g, "&#39;");
  }

  function escapeAttr(value) {
    return escapeHtml(value);
  }

  function icon(name, extraClass = "") {
    return `<svg class="icon ${extraClass}" aria-hidden="true"><use href="#i-${name}"></use></svg>`;
  }

  function formatNumber(value) {
    const number = Number(value);
    if (!Number.isFinite(number)) return "0";
    return new Intl.NumberFormat("ru-RU").format(number);
  }

  function formatBytes(value) {
    const bytes = Number(value);
    if (!Number.isFinite(bytes) || bytes <= 0) return "0 Б";
    const units = ["Б", "КБ", "МБ", "ГБ", "ТБ"];
    const index = Math.min(Math.floor(Math.log(bytes) / Math.log(1024)), units.length - 1);
    const amount = bytes / Math.pow(1024, index);
    const digits = index === 0 || amount >= 100 ? 0 : amount >= 10 ? 1 : 2;
    return `${new Intl.NumberFormat("ru-RU", { maximumFractionDigits: digits }).format(amount)} ${units[index]}`;
  }

  function plural(value, one, few, many) {
    const number = Math.abs(Number(value)) % 100;
    const last = number % 10;
    if (number > 10 && number < 20) return many;
    if (last === 1) return one;
    if (last >= 2 && last <= 4) return few;
    return many;
  }

  function formatDate(value) {
    if (value == null || value === "") return "";
    if (typeof value === "number") {
      const date = new Date(value * 1000);
      if (!Number.isNaN(date.getTime())) {
        return new Intl.DateTimeFormat("ru-RU", {
          day: "2-digit",
          month: "short",
          year: "numeric",
        }).format(date);
      }
    }
    return String(value);
  }

  function formatDateTime(value) {
    const date = new Date(value);
    if (Number.isNaN(date.getTime())) return "";
    return new Intl.DateTimeFormat("ru-RU", {
      day: "2-digit",
      month: "short",
      hour: "2-digit",
      minute: "2-digit",
    }).format(date);
  }

  function initial(name) {
    const trimmed = String(name || "").trim();
    return trimmed ? trimmed.slice(0, 1).toUpperCase() : "Г";
  }

  function truncate(value, limit) {
    const text = String(value || "");
    return text.length > limit ? `${text.slice(0, limit - 1)}…` : text;
  }

  function safeUrl(value, { image = false } = {}) {
    if (!value) return null;
    try {
      const url = new URL(String(value), window.location.href);
      const allowed = image
        ? ["http:", "https:", "data:"]
        : ["http:", "https:"];
      return allowed.includes(url.protocol) ? url.href : null;
    } catch {
      return null;
    }
  }

  function readJson(key, fallback) {
    try {
      const raw = localStorage.getItem(key);
      if (!raw) return fallback;
      const value = JSON.parse(raw);
      return value == null ? fallback : value;
    } catch {
      return fallback;
    }
  }

  function writeJson(key, value) {
    try {
      localStorage.setItem(key, JSON.stringify(value));
    } catch {
      /* private mode / quota — non-fatal */
    }
  }

  function errorInfo(error) {
    if (error == null) return { code: "error", message: "Неизвестная ошибка" };
    if (typeof error === "string") return { code: "error", message: error };
    if (typeof error === "object") {
      const message = error.message || error.error || error.toString?.() || "Неизвестная ошибка";
      return { code: String(error.code || "error"), message: String(message) };
    }
    return { code: "error", message: String(error) };
  }

  async function call(command, args) {
    if (!invoke) {
      throw {
        code: "backend",
        message: "Backend Tauri недоступен. Запустите приложение через cargo run или установленный пакет.",
      };
    }
    return invoke(command, args);
  }

  /* ------------------------------------------------------------------ */
  /* Toasts                                                             */
  /* ------------------------------------------------------------------ */

  function toast(message, kind = "success", timeout = 4200) {
    const region = $("#toast-region");
    if (!region) return;
    while (region.children.length >= 4) {
      region.firstElementChild.remove();
    }
    const iconName = kind === "error" ? "alert" : kind === "warning" ? "alert" : kind === "info" ? "info" : "check";
    const element = document.createElement("div");
    element.className = `toast toast--${kind}`;
    element.innerHTML = `
      <span class="toast__icon">${icon(iconName)}</span>
      <span class="toast__message"></span>
      <button class="toast__close" type="button" aria-label="Закрыть">${icon("close")}</button>
    `;
    element.querySelector(".toast__message").textContent = String(message);
    const dismiss = () => {
      if (element.classList.contains("is-leaving")) return;
      element.classList.add("is-leaving");
      window.setTimeout(() => element.remove(), 220);
    };
    element.querySelector(".toast__close").addEventListener("click", dismiss);
    region.appendChild(element);
    if (timeout > 0) window.setTimeout(dismiss, timeout);
  }

  /* ------------------------------------------------------------------ */
  /* Theme                                                              */
  /* ------------------------------------------------------------------ */

  function applyTheme(snapshot) {
    if (!snapshot || !snapshot.tokens) return;
    state.theme = snapshot;
    const root = document.documentElement;
    root.dataset.theme = snapshot.mode === "light" ? "light" : "dark";
    Object.entries(TOKEN_MAP).forEach(([key, variable]) => {
      const value = snapshot.tokens[key];
      if (value) root.style.setProperty(variable, value);
    });
    // The token set has both `seed` and `success`; older palettes may only
    // provide one of them.
    if (!snapshot.tokens.seed && snapshot.tokens.success) {
      root.style.setProperty("--md-seed", snapshot.tokens.success);
    }
    const meta = $('meta[name="theme-color"]');
    if (meta && snapshot.tokens.surface) meta.setAttribute("content", snapshot.tokens.surface);
    renderThemeInfo();
  }

  function modeLabel(mode) {
    return mode === "light" ? "Светлая" : mode === "dark" ? "Тёмная" : "Авто";
  }

  function renderThemeInfo() {
    const theme = state.theme;
    if (!theme) return;
    const source = theme.source || "Material Design 3";
    const sourceKind = theme.sourceKind || "fallback";
    const mode = theme.mode === "light" ? "Светлая" : "Тёмная";

    const sourceNode = $("#settings-theme-source");
    if (sourceNode) {
      sourceNode.textContent = `${source} · ${mode}${theme.fallback ? " · резервная" : ""}`;
    }
    const previewLabel = $("#theme-preview-label");
    if (previewLabel) previewLabel.textContent = `${sourceKind} / ${theme.mode}`;

    const sourceSelect = $("#settings-theme-source-select");
    if (sourceSelect && state.config) {
      sourceSelect.value = state.config.theme?.source || "auto";
    }

    const modeSelect = $("#settings-theme-mode");
    if (modeSelect && state.config) modeSelect.value = state.config.theme?.mode || "auto";

    const quick = $("#theme-quick");
    if (quick) {
      const modeSetting = state.config?.theme?.mode || "auto";
      const iconName = modeSetting === "auto" ? "monitor" : modeSetting === "dark" ? "moon" : "sun";
      quick.innerHTML = icon(iconName);
      quick.title = `Тема: ${modeLabel(modeSetting)}`;
      quick.setAttribute("aria-label", quick.title);
    }
  }

  async function refreshTheme() {
    try {
      const theme = await call("refresh_theme");
      applyTheme(theme);
      toast("Тема обновлена", "info", 2400);
    } catch (error) {
      toast(errorInfo(error).message, "error");
    }
  }

  async function cycleTheme() {
    if (!state.config || state.themeBusy) return;
    const modes = ["auto", "dark", "light"];
    const current = state.config.theme?.mode || "auto";
    const resolved = state.theme?.mode === "light" ? "light" : "dark";
    // Skip a candidate that resolves to the current appearance (for example
    // "dark" while "auto" is already dark), otherwise the button looks broken.
    let next = current;
    for (let step = 1; step <= modes.length; step += 1) {
      const candidate = modes[(modes.indexOf(current) + step) % modes.length];
      const candidateResolved = candidate === "auto" ? resolved : candidate;
      if (candidateResolved !== resolved) {
        next = candidate;
        break;
      }
    }
    if (next === current) next = resolved === "dark" ? "light" : "dark";
    state.themeBusy = true;
    const button = $("#theme-quick");
    if (button) button.disabled = true;
    try {
      const config = clone(state.config);
      config.theme = { ...(config.theme || {}), mode: next };
      const result = await call("save_settings", {
        config,
        proxyPassword: null,
        torrentPassword: null,
      });
      state.config = result.config;
      applyTheme(result.theme);
      renderThemeInfo();
      toast(`Тема: ${modeLabel(next)}`, "info", 2200);
    } catch (error) {
      toast(errorInfo(error).message, "error");
    } finally {
      state.themeBusy = false;
      if (button) button.disabled = false;
    }
  }

  async function subscribeTheme() {
    if (!listen) return;
    try {
      await listen("theme-changed", (event) => {
        if (event && event.payload) {
          applyTheme(event.payload);
          toast("Палитра обновлена из системы", "info", 2200);
        }
      });
    } catch {
      /* theme hot-reload is optional */
    }
  }

  /* ------------------------------------------------------------------ */
  /* Session                                                            */
  /* ------------------------------------------------------------------ */

  function renderSession() {
    const session = state.session || {};
    const authenticated = Boolean(session.authenticated);
    const username = session.username || readJson(USERNAME_KEY, "") || "";
    const display = authenticated ? username || "Аккаунт" : "Гость";

    const chip = $("#connection-chip");
    if (chip) {
      chip.classList.toggle("is-authenticated", authenticated);
      chip.title = session.message || (authenticated ? "Сессия активна" : "Вход не выполнен");
    }
    const label = $("#connection-label");
    if (label) label.textContent = display;

    const loginTop = $("#login-top");
    if (loginTop) {
      loginTop.innerHTML = `${icon("user")}<span>${escapeHtml(authenticated ? truncate(username || "Аккаунт", 18) : "Войти")}</span>`;
      loginTop.title = authenticated ? "Настройки аккаунта" : "Войти в RuTracker";
    }

    const avatar = $("#account-avatar");
    if (avatar) avatar.textContent = initial(authenticated ? username : "Гость");
    const account = $("#account-button");
    if (account) account.classList.toggle("is-authenticated", authenticated);

    const accountStatus = $("#settings-account-status");
    if (accountStatus) {
      accountStatus.textContent = authenticated
        ? `Вы вошли как ${username || "пользователь"}${session.verified ? "" : " · сессия не проверена"}`
        : session.message || "Вход не выполнен";
    }
    const settingsLogin = $("#settings-login");
    if (settingsLogin) settingsLogin.disabled = authenticated;
    const settingsLogout = $("#settings-logout");
    if (settingsLogout) settingsLogout.disabled = !authenticated;
  }

  async function verifySession() {
    if (!state.session?.authenticated) return;
    try {
      const session = await call("check_session");
      state.session = session;
      renderSession();
      if (!session.authenticated) {
        toast("Сессия RuTracker истекла — войдите снова", "warning", 6000);
      }
    } catch {
      // Offline is not a reason to drop a locally stored session.
    }
  }

  function openLogin() {
    const dialog = $("#login-dialog");
    if (!dialog || dialog.open) return;
    const username = state.session?.username || readJson(USERNAME_KEY, "") || "";
    const usernameInput = $("#login-username");
    if (usernameInput) usernameInput.value = username;
    const password = $("#login-password");
    if (password) password.value = "";
    const error = $("#login-error");
    if (error) {
      error.hidden = true;
      error.textContent = "";
    }
    const challenge = state.loginChallenge;
    if (challenge) {
      showCaptcha(challenge, "");
    } else {
      hideCaptcha();
    }
    if (typeof dialog.showModal === "function") dialog.showModal();
    else dialog.setAttribute("open", "");
    window.setTimeout(() => {
      const target = challenge ? $("#login-captcha") : $("#login-browser") || usernameInput;
      target?.focus();
    }, 60);
  }

  function hideCaptcha() {
    const block = $("#captcha-block");
    if (block) block.hidden = true;
    const input = $("#login-captcha");
    if (input) input.value = "";
  }

  function showCaptcha(challenge, message) {
    const block = $("#captcha-block");
    if (!block) return;
    block.hidden = false;
    const image = $("#captcha-image");
    if (image) {
      if (challenge?.imageDataUrl) {
        image.src = challenge.imageDataUrl;
        image.hidden = false;
      } else {
        image.removeAttribute("src");
        image.hidden = true;
      }
    }
    const hint = $("#captcha-hint");
    if (hint) hint.textContent = challenge?.hint || "Введите код с картинки.";
    if (message) {
      const error = $("#login-error");
      if (error) {
        error.hidden = false;
        error.textContent = message;
      }
    }
    $("#login-captcha")?.focus();
  }

  async function submitLogin(event) {
    event.preventDefault();
    if (state.loginBusy) return;
    const username = $("#login-username")?.value.trim() || "";
    const password = $("#login-password")?.value || "";
    const captcha = $("#login-captcha")?.value.trim() || "";
    const error = $("#login-error");
    if (!username || !password) {
      if (error) {
        error.hidden = false;
        error.textContent = "Введите имя пользователя и пароль.";
      }
      return;
    }
    if (state.loginChallenge && !captcha) {
      if (error) {
        error.hidden = false;
        error.textContent = "Введите код с картинки.";
      }
      $("#login-captcha")?.focus();
      return;
    }

    state.loginBusy = true;
    const submit = $("#login-submit");
    if (submit) submit.disabled = true;
    const spinner = $(".button__spinner", submit || document);
    if (spinner) spinner.hidden = false;
    if (error) {
      error.hidden = true;
      error.textContent = "";
    }

    try {
      const outcome = await call("login", {
        username,
        password,
        captcha: captcha || null,
      });

      if (outcome.status === "success") {
        state.loginChallenge = null;
        state.session = {
          authenticated: true,
          verified: true,
          username: outcome.username || username,
          message: "Вход выполнен",
        };
        writeJson(USERNAME_KEY, state.session.username);
        $("#login-dialog")?.close();
        hideCaptcha();
        renderSession();
        toast(`Добро пожаловать, ${state.session.username}!`, "success");
        loadCategories(false);
      } else if (outcome.status === "captchaRequired") {
        state.loginChallenge = outcome.challenge || null;
        showCaptcha(outcome.challenge, outcome.message || "Введите код с картинки.");
      } else {
        state.session = {
          authenticated: false,
          verified: false,
          username: null,
          message: outcome.message || "Не удалось войти",
        };
        renderSession();
        if (error) {
          error.hidden = false;
          error.textContent = outcome.message || "Не удалось войти.";
        }
        toast(outcome.message || "Не удалось войти", "error", 6000);
      }
    } catch (errorObject) {
      const info = errorInfo(errorObject);
      if (info.code === "cloudflare") {
        setBrowserCardAttention(true);
        showLoginError("RuTracker просит подтвердить, что вы человек. Нажмите «Войти через Firefox».");
        toast("Нужна проверка Cloudflare — войдите через Firefox", "warning", 7000);
      } else {
        showLoginError(info.message);
        toast(info.message, "error", 6500);
      }
    } finally {
      state.loginBusy = false;
      if (submit) submit.disabled = false;
      if (spinner) spinner.hidden = true;
    }
  }

  function showLoginError(message) {
    const error = $("#login-error");
    if (!error) return;
    error.hidden = false;
    error.textContent = message;
  }

  function setBrowserCardAttention(active) {
    $("#login-browser-card")?.classList.toggle("is-attention", Boolean(active));
  }

  async function browserLogin() {
    await runBrowserLogin("browser_login", {
      button: $("#login-browser"),
      toast: "Открылся Firefox. Войдите в RuTracker — сессия импортируется автоматически.",
      status: "Ожидаем вход в Firefox…",
    });
  }

  async function importFirefoxSession() {
    await runBrowserLogin("import_firefox_session", {
      button: $("#login-import"),
      toast: "Читаем сессию RuTracker из Firefox…",
      status: "Ищем сохранённую сессию Firefox…",
    });
  }

  async function runBrowserLogin(command, options) {
    if (state.browserLoginBusy) return;
    state.browserLoginBusy = true;
    const activeButton = options.button;
    const buttons = [$("#login-browser"), $("#login-import")].filter(Boolean);
    const status = $("#login-browser-status");
    const error = $("#login-error");
    buttons.forEach((button) => {
      button.disabled = true;
    });
    $(".button__spinner", activeButton || document)?.removeAttribute("hidden");
    if (status) {
      status.hidden = false;
      status.textContent = options.status;
    }
    if (error) {
      error.hidden = true;
      error.textContent = "";
    }
    toast(options.toast, "info", 8000);
    try {
      const payload = await call(command);
      await handleBrowserLoginResult(payload);
    } catch (errorObject) {
      const info = errorInfo(errorObject);
      showLoginError(info.message);
      toast(info.message, "error", 6500);
    } finally {
      state.browserLoginBusy = false;
      buttons.forEach((button) => {
        button.disabled = false;
      });
      $(".button__spinner", activeButton || document)?.setAttribute("hidden", "");
      if (status) status.hidden = true;
    }
  }

  async function cancelBrowserLogin() {
    if (!state.browserLoginBusy) return;
    try {
      await call("cancel_browser_login");
    } catch {
      /* the command result is enough */
    }
  }

  async function handleBrowserLoginResult(payload) {
    if (!payload || typeof payload !== "object") return;
    if (payload.status === "success" || payload.status === "imported") {
      const session = payload.session || {
        authenticated: true,
        verified: false,
        username: null,
        message: "Вход выполнен через Firefox",
      };
      state.session = session;
      state.loginChallenge = null;
      if (session.username) writeJson(USERNAME_KEY, session.username);
      setBrowserCardAttention(false);
      $("#login-dialog")?.close();
      hideCaptcha();
      renderSession();
      if (payload.status === "imported") {
        toast(
          payload.message || "Cookies импортированы, но сессию пока не удалось проверить",
          "warning",
          8000
        );
      } else {
        toast(
          session.username ? `Добро пожаловать, ${session.username}!` : "Вход выполнен через Firefox",
          "success",
          5000
        );
      }
      loadCategories(false);
      if (
        payload.status === "success" &&
        state.searchStatus === "error" &&
        (state.searchError?.code === "auth_required" || state.searchError?.code === "cloudflare")
      ) {
        runSearch(state.search?.page || 0);
      }
      return;
    }

    const message = payload.message || "Не удалось войти через Firefox";
    if (payload.status === "cancelled" || payload.status === "pending") {
      toast(message, "info", 4500);
      return;
    }
    if (payload.status === "timeout") {
      showLoginError(message);
      toast(message, "warning", 6500);
      return;
    }
    showLoginError(message);
    toast(message, "error", 6500);
  }

  async function subscribeBrowserLogin() {
    if (!listen) return;
    try {
      await listen("browser-login", (event) => {
        if (state.browserLoginBusy) return;
        if (event && event.payload) handleBrowserLoginResult(event.payload);
      });
    } catch {
      /* the command result is enough */
    }
  }

  async function logout() {
    const confirmed = await askConfirm(
      "Выйти из RuTracker?",
      "Локальная сессия и сохранённый пароль будут удалены с этого устройства.",
      "Выйти"
    );
    if (!confirmed) return;
    try {
      const session = await call("logout");
      state.session = session;
      state.loginChallenge = null;
      localStorage.removeItem(USERNAME_KEY);
      renderSession();
      toast("Вы вышли из RuTracker", "info");
    } catch (error) {
      toast(errorInfo(error).message, "error");
    }
  }

  /* ------------------------------------------------------------------ */
  /* Confirm + image dialogs                                            */
  /* ------------------------------------------------------------------ */

  function askConfirm(title, text, okLabel = "Подтвердить") {
    return new Promise((resolve) => {
      const dialog = $("#confirm-dialog");
      if (!dialog) {
        resolve(window.confirm(text));
        return;
      }
      $("#confirm-title").textContent = title;
      $("#confirm-text").textContent = text;
      $("#confirm-ok").textContent = okLabel;

      let settled = false;
      const finish = (value) => {
        if (settled) return;
        settled = true;
        dialog.close();
        $("#confirm-ok").removeEventListener("click", onOk);
        $("#confirm-cancel").removeEventListener("click", onCancel);
        dialog.removeEventListener("cancel", onCancel);
        resolve(value);
      };
      const onOk = () => finish(true);
      const onCancel = (event) => {
        event?.preventDefault?.();
        finish(false);
      };
      $("#confirm-ok").addEventListener("click", onOk);
      $("#confirm-cancel").addEventListener("click", onCancel);
      dialog.addEventListener("cancel", onCancel);
      if (typeof dialog.showModal === "function") dialog.showModal();
      else dialog.setAttribute("open", "");
    });
  }

  function openImage(url) {
    const safe = safeUrl(url, { image: true });
    if (!safe) return;
    const dialog = $("#image-dialog");
    const image = $("#image-dialog-img");
    if (!dialog || !image) return;
    if (dialog.open) dialog.close();
    image.src = safe;
    image.alt = "Изображение из раздачи";
    if (typeof dialog.showModal === "function") dialog.showModal();
    else dialog.setAttribute("open", "");
  }

  /* ------------------------------------------------------------------ */
  /* Search                                                             */
  /* ------------------------------------------------------------------ */

  function loadSearchSettings() {
    return readJson(SEARCH_KEY, {});
  }

  function saveSearchSettings() {
    writeJson(SEARCH_KEY, {
      category: $("#filter-category")?.value || "-1",
      sort: $("#filter-sort")?.value || "date",
      time: $("#filter-time")?.value || "all",
      order: state.order,
      seeded: Boolean($("#filter-seeded")?.checked),
      minSeeds: Number($("#filter-min-seeds")?.value || 0),
    });
  }

  function hydrateSearchDefaults() {
    const saved = loadSearchSettings();
    const config = state.config || {};
    const category = saved.category || "-1";
    const sort = saved.sort || "date";
    const time = saved.time || "all";
    state.order = saved.order === "asc" ? "asc" : "desc";
    const seeded = typeof saved.seeded === "boolean" ? saved.seeded : config.onlySeeded !== false;
    const minSeeds = Number.isFinite(Number(saved.minSeeds))
      ? Number(saved.minSeeds)
      : Number(config.minSeeds || 1);

    renderCategoryOptions(category);
    const sortSelect = $("#filter-sort");
    if (sortSelect) sortSelect.value = sort;
    const timeSelect = $("#filter-time");
    if (timeSelect) timeSelect.value = time;
    const seededInput = $("#filter-seeded");
    if (seededInput) seededInput.checked = seeded;
    const minInput = $("#filter-min-seeds");
    if (minInput) minInput.value = Math.max(0, minSeeds);
    $$(".segmented__item[data-order]").forEach((button) => {
      button.setAttribute("aria-pressed", String(button.dataset.order === state.order));
    });
    renderFilterBadges();
  }

  function renderCategoryOptions(selected) {
    const select = $("#filter-category");
    if (!select) return;
    const current = selected || select.value || "-1";
    const groups = new Map();
    (state.categories || []).forEach((category) => {
      const group = category.group || "Разделы";
      if (!groups.has(group)) groups.set(group, []);
      groups.get(group).push(category);
    });

    let html = '<option value="-1">Все разделы</option>';
    groups.forEach((categories, group) => {
      html += `<optgroup label="${escapeAttr(group)}">`;
      categories.forEach((category) => {
        const prefix = Number(category.depth) > 0 ? "— " : "";
        html += `<option value="${escapeAttr(category.id)}">${escapeHtml(prefix + category.name)}</option>`;
      });
      html += "</optgroup>";
    });
    select.innerHTML = html;
    const exists = Array.from(select.options).some((option) => option.value === current);
    select.value = exists ? current : "-1";
  }

  async function loadCategories(refresh = false) {
    try {
      const categories = await call("get_categories", { refresh });
      if (Array.isArray(categories) && categories.length) {
        state.categories = categories;
        renderCategoryOptions($("#filter-category")?.value || "-1");
      }
    } catch (error) {
      console.warn("categories:", errorInfo(error).message);
    }
  }

  function currentCategoryName() {
    const select = $("#filter-category");
    if (!select || select.value === "-1") return "Все разделы";
    const option = select.selectedOptions && select.selectedOptions[0];
    return option ? option.textContent.replace(/^—\s*/, "") : "Раздел";
  }

  function buildSearchQuery(page) {
    const category = $("#filter-category")?.value || "-1";
    const minSeeds = Math.max(0, Number.parseInt($("#filter-min-seeds")?.value || "0", 10) || 0);
    return {
      query: $("#search-input")?.value.trim() || "",
      forums: category === "-1" ? ["-1"] : [category],
      sort: $("#filter-sort")?.value || "date",
      order: state.order,
      time: $("#filter-time")?.value || "all",
      page,
      onlySeeded: Boolean($("#filter-seeded")?.checked),
      minSeeds,
    };
  }

  function renderFilterBadges() {
    const container = $("#active-filters");
    if (!container) return;
    const category = $("#filter-category")?.value || "-1";
    const sort = $("#filter-sort")?.value || "date";
    const time = $("#filter-time")?.value || "all";
    const seeded = Boolean($("#filter-seeded")?.checked);
    const minSeeds = Math.max(0, Number.parseInt($("#filter-min-seeds")?.value || "0", 10) || 0);
    const query = state.search?.query?.query || "";

    const chips = [];
    if (query) chips.push(`<span class="chip">${icon("search")}${escapeHtml(truncate(query, 34))}</span>`);
    if (category !== "-1") chips.push(`<span class="chip">${icon("grid")}${escapeHtml(currentCategoryName())}</span>`);
    if (sort !== "date") chips.push(`<span class="chip">${icon("list")}${escapeHtml(SORT_LABELS[sort] || sort)}</span>`);
    if (time !== "all") chips.push(`<span class="chip">${icon("calendar")}${escapeHtml(TIME_LABELS[time] || time)}</span>`);
    if (state.order === "asc") chips.push(`<span class="chip">${icon("arrow-up-right")}По возрастанию</span>`);
    if (!seeded) chips.push(`<span class="chip">${icon("seed")}Все раздачи</span>`);
    // The default minSeeds=1 is already implied by the "only seeded" switch;
    // showing a separate chip for it would make the filter bar noisy.
    const seedThreshold = minSeeds > 1 || (!seeded && minSeeds > 0);
    if (seedThreshold) chips.push(`<span class="chip">${icon("seed")}от ${formatNumber(minSeeds)} сидов</span>`);
    container.innerHTML = chips.join("");

    let count = 0;
    if (category !== "-1") count += 1;
    if (sort !== "date") count += 1;
    if (time !== "all") count += 1;
    if (state.order === "asc") count += 1;
    if (!seeded) count += 1;
    if (seedThreshold) count += 1;
    const badge = $("#filter-count");
    if (badge) {
      badge.textContent = String(count);
      badge.hidden = count === 0;
    }
  }

  function setFiltersOpen(open) {
    state.filtersOpen = Boolean(open);
    const filters = $("#filters");
    if (filters) filters.hidden = !state.filtersOpen;
    const toggle = $("#filter-toggle");
    if (toggle) toggle.setAttribute("aria-expanded", String(state.filtersOpen));
  }

  function resetFilters() {
    const category = $("#filter-category");
    if (category) category.value = "-1";
    const sort = $("#filter-sort");
    if (sort) sort.value = "date";
    const time = $("#filter-time");
    if (time) time.value = "all";
    state.order = "desc";
    $$(".segmented__item[data-order]").forEach((button) => {
      button.setAttribute("aria-pressed", String(button.dataset.order === "desc"));
    });
    const seeded = $("#filter-seeded");
    if (seeded) seeded.checked = state.config?.onlySeeded !== false;
    const minSeeds = $("#filter-min-seeds");
    if (minSeeds) minSeeds.value = Math.max(0, Number(state.config?.minSeeds ?? 1));
    const input = $("#search-input");
    if (input) input.value = "";
    state.search = null;
    state.searchStatus = "idle";
    state.searchError = null;
    renderFilterBadges();
    saveSearchSettings();
    renderSearchState();
  }

  async function runSearch(page = 0) {
    if (state.searchStatus === "loading") return;
    const query = buildSearchQuery(page);
    state.searchStatus = "loading";
    state.searchError = null;
    state.searchAction = "search";
    saveSearchSettings();
    renderSearchState();

    try {
      const data = await call("search", { query });
      if (!data || !Array.isArray(data.items)) throw new Error("Некорректный ответ поиска");
      state.search = data;
      state.searchStatus = "ready";
      renderFilterBadges();
      renderSearchState();
      if (page > 0) {
        $("#results-title")?.scrollIntoView({ behavior: "smooth", block: "start" });
      }
    } catch (error) {
      const info = errorInfo(error);
      state.searchStatus = "error";
      state.searchError = info;
      state.searchAction =
        info.code === "cloudflare" ? "browser-login" : info.code === "auth_required" ? "login" : "search";
      renderSearchState();
      if (info.code === "auth_required") {
        toast("Для поиска нужно войти в RuTracker", "warning", 5500);
      } else if (info.code === "cloudflare") {
        toast("RuTracker просит подтверждение Cloudflare — войдите через Firefox", "warning", 7000);
      } else {
        toast(info.message, "error", 6000);
      }
    }
  }

  function renderSearchState() {
    const status = state.searchStatus;
    const items = state.search?.items || [];
    const skeleton = $("#search-skeleton");
    const empty = $("#search-empty");
    const results = $("#results");
    const pagination = $("#pagination");
    const subtitle = $("#results-subtitle");
    const title = $("#search-empty-title");
    const text = $("#search-empty-text");
    const action = $("#search-empty-action");

    if (skeleton) skeleton.hidden = status !== "loading";
    if ((status === "loading" || status === "idle" || status === "error") && results) {
      results.innerHTML = "";
    }
    if (pagination) pagination.hidden = true;

    let showEmpty = status === "idle" || status === "error";
    if (status === "ready" && items.length === 0) showEmpty = true;
    if (empty) empty.hidden = !showEmpty;

    if (status === "loading") {
      if (subtitle) subtitle.textContent = "Ищем на RuTracker…";
      if (results) results.innerHTML = "";
    } else if (status === "idle") {
      if (subtitle) subtitle.textContent = "Введите запрос или выберите раздел, чтобы начать поиск.";
      if (title) title.textContent = "Начните поиск";
      if (text) text.textContent = "Введите название раздачи, актёра или исполнителя. Можно сразу открыть свежие раздачи.";
      if (action) {
        action.textContent = "Показать новинки";
        action.dataset.action = "search";
      }
    } else if (status === "error") {
      const info = state.searchError || { code: "error", message: "Не удалось загрузить результаты" };
      const needsLogin = info.code === "auth_required";
      const needsBrowser = info.code === "cloudflare";
      if (subtitle) subtitle.textContent = info.message;
      if (title) {
        title.textContent = needsBrowser ? "Проверка Cloudflare" : needsLogin ? "Нужен вход" : "Ошибка загрузки";
      }
      if (text) {
        text.textContent = needsBrowser
          ? "RuTracker просит подтвердить, что вы человек. Нажмите «Войти через Firefox», войдите в открывшемся браузере — cookies сессии вернутся в приложение."
          : needsLogin
            ? "Войдите в аккаунт RuTracker, чтобы искать раздачи."
            : info.message;
      }
      if (action) {
        action.textContent = needsBrowser ? "Войти через Firefox" : needsLogin ? "Войти" : "Повторить";
        action.dataset.action = needsBrowser ? "browser-login" : needsLogin ? "login" : "search";
      }
    } else {
      const page = state.search?.page || 0;
      const totalPages = state.search?.totalPages;
      const total = state.search?.totalResults ?? items.length;
      if (subtitle) {
        subtitle.textContent = items.length === 0
          ? "По этому запросу ничего не найдено."
          : `${formatNumber(total)} ${plural(total, "раздача", "раздачи", "раздач")} · страница ${page + 1}${totalPages ? ` из ${totalPages}` : ""}`;
      }
      if (items.length === 0) {
        if (title) title.textContent = "Ничего не найдено";
        if (text) text.textContent = "Попробуйте изменить запрос, выбрать другой раздел или снять фильтр «Только с сидами».";
        if (action) {
          action.textContent = "Сбросить фильтры";
          action.dataset.action = "reset";
        }
      }
      renderResults();
      renderPagination();
    }
  }

  function resultCard(item) {
    const id = Number(item.id);
    const title = item.title || `Раздача ${id}`;
    const seeds = Number(item.seeds || 0);
    const leeches = Number(item.leeches || 0);
    const downloads = Number(item.downloads || 0);
    const size = item.sizeHuman || formatBytes(item.sizeBytes);
    const registered = formatDate(item.registered || item.registeredTs);
    const status = item.status ? `<span class="tag">${escapeHtml(item.status)}</span>` : "";
    return `
      <article class="result-card ${seeds > 0 ? "has-seeds" : ""}" data-id="${id}">
        <span class="result-card__accent" aria-hidden="true"></span>
        <div class="result-card__main">
          <button class="result-card__title" type="button" data-action="topic" data-id="${id}" title="${escapeAttr(title)}">${escapeHtml(title)}</button>
          <div class="result-card__meta">
            ${item.category ? `<span class="meta-category">${escapeHtml(item.category)}</span><span class="dot"></span>` : ""}
            ${item.author ? `<span>${escapeHtml(item.author)}</span><span class="dot"></span>` : ""}
            ${registered ? `<span>${escapeHtml(registered)}</span>` : ""}
          </div>
          <div class="result-card__stats">
            <span class="stat stat--seeds" title="Сиды">${icon("seed")}${formatNumber(seeds)}</span>
            <span class="stat stat--leeches" title="Личи">${icon("leech")}${formatNumber(leeches)}</span>
            <span class="stat stat--size" title="Размер">${icon("size")}${escapeHtml(size)}</span>
            <span class="stat" title="Скачивания">${icon("download")}${formatNumber(downloads)}</span>
            ${status}
          </div>
        </div>
        <div class="result-card__actions">
          <button class="icon-button action-download" type="button" data-action="download" data-id="${id}" data-title="${escapeAttr(title)}" title="Скачать .torrent" aria-label="Скачать .torrent">${icon("download")}</button>
          <button class="icon-button action-send" type="button" data-action="send" data-id="${id}" data-title="${escapeAttr(title)}" title="Отправить в torrent-клиент" aria-label="Отправить в torrent-клиент">${icon("send")}</button>
          <button class="icon-button action-topic" type="button" data-action="topic" data-id="${id}" title="Открыть раздачу" aria-label="Открыть раздачу">${icon("arrow-right")}</button>
        </div>
      </article>
    `;
  }

  function renderResults() {
    const container = $("#results");
    if (!container) return;
    const items = state.search?.items || [];
    container.innerHTML = items.map(resultCard).join("");
  }

  function pageWindow(current, total) {
    const pages = new Set([0, total - 1, current, current - 1, current + 1]);
    if (current < 3) [1, 2, 3].forEach((page) => pages.add(page));
    if (current > total - 4) [total - 2, total - 3, total - 4].forEach((page) => pages.add(page));
    const sorted = Array.from(pages)
      .filter((page) => page >= 0 && page < total)
      .sort((a, b) => a - b);
    const output = [];
    let previous = null;
    sorted.forEach((page) => {
      if (previous != null && page - previous > 1) output.push("…");
      output.push(page);
      previous = page;
    });
    return output;
  }

  function renderPagination() {
    const container = $("#pagination");
    if (!container) return;
    const data = state.search;
    const total = Number(data?.totalPages || 0);
    if (!data || total <= 1 || data.items?.length === 0) {
      container.hidden = true;
      container.innerHTML = "";
      return;
    }
    const current = Number(data.page || 0);
    const parts = [];
    parts.push(`<button type="button" data-page="${current - 1}" ${current <= 0 ? "disabled" : ""} aria-label="Предыдущая страница">${icon("chevron-left")}</button>`);
    pageWindow(current, total).forEach((page) => {
      if (page === "…") {
        parts.push('<span class="pagination__ellipsis">…</span>');
      } else {
        parts.push(`<button type="button" data-page="${page}" class="${page === current ? "is-current" : ""}" ${page === current ? 'aria-current="page"' : ""}>${page + 1}</button>`);
      }
    });
    parts.push(`<button type="button" data-page="${current + 1}" ${current >= total - 1 ? "disabled" : ""} aria-label="Следующая страница">${icon("chevron-right")}</button>`);
    container.innerHTML = parts.join("");
    container.hidden = false;
  }

  async function handleResultAction(action, id, title) {
    if (action === "topic") {
      openTopic(id);
    } else if (action === "download") {
      await downloadTorrent(id, title);
    } else if (action === "send") {
      await sendTorrent(id, title);
    }
  }

  /* ------------------------------------------------------------------ */
  /* Torrents                                                           */
  /* ------------------------------------------------------------------ */

  function loadDownloads() {
    const value = readJson(DOWNLOADS_KEY, []);
    return Array.isArray(value) ? value.filter((entry) => entry && typeof entry === "object") : [];
  }

  function saveDownloads() {
    writeJson(DOWNLOADS_KEY, state.downloads.slice(0, 60));
  }

  function addDownload(entry) {
    const record = { at: Date.now(), ...entry };
    state.downloads = state.downloads.filter((item) => {
      if (record.id && item.id) return !(Number(item.id) === Number(record.id) && item.kind === record.kind);
      return item.path !== record.path;
    });
    state.downloads.unshift(record);
    state.downloads = state.downloads.slice(0, 60);
    saveDownloads();
    renderDownloads();
  }

  function downloadEntryIcon(kind) {
    return kind === "client" ? "send" : kind === "magnet" ? "magnet" : "download";
  }

  function renderDownloads() {
    const list = $("#downloads-list");
    const empty = $("#downloads-empty");
    if (!list) return;
    const entries = state.downloads;
    if (empty) empty.hidden = entries.length > 0;
    list.innerHTML = entries.map((entry, index) => {
      const title = entry.title || (entry.id ? `Раздача ${entry.id}` : "Файл");
      const kind = KIND_LABELS[entry.kind] || KIND_LABELS.torrent;
      const size = entry.bytes ? formatBytes(entry.bytes) : "";
      const path = entry.path ? `<code title="${escapeAttr(entry.path)}">${escapeHtml(truncate(entry.path, 90))}</code>` : "";
      return `
        <article class="download-row">
          <span class="download-row__icon">${icon(downloadEntryIcon(entry.kind))}</span>
          <div class="download-row__main">
            <div class="download-row__title" title="${escapeAttr(title)}">${escapeHtml(title)}</div>
            <div class="download-row__meta">
              <span>${escapeHtml(formatDateTime(entry.at))}</span>
              <span>${escapeHtml(kind)}</span>
              ${size ? `<span>${escapeHtml(size)}</span>` : ""}
              ${path}
            </div>
          </div>
          <div class="download-row__actions">
            ${entry.path && entry.kind === "torrent" ? `<button class="icon-button" type="button" data-download-action="folder" data-index="${index}" title="Показать в папке" aria-label="Показать в папке">${icon("folder")}</button>` : ""}
            ${entry.id ? `<button class="icon-button" type="button" data-download-action="send" data-index="${index}" title="Отправить в torrent-клиент" aria-label="Отправить в torrent-клиент">${icon("send")}</button>` : ""}
            ${entry.id ? `<button class="icon-button" type="button" data-download-action="topic" data-index="${index}" title="Открыть раздачу" aria-label="Открыть раздачу">${icon("arrow-right")}</button>` : ""}
            <button class="icon-button" type="button" data-download-action="remove" data-index="${index}" title="Удалить из истории" aria-label="Удалить из истории">${icon("close")}</button>
          </div>
        </article>
      `;
    }).join("");
  }

  async function downloadTorrent(id, title) {
    try {
      // The torrent is written by the Rust backend straight into the download
      // directory. Do not hand it to xdg-open: on many systems the default
      // handler for .torrent is a browser, which would open a second app and
      // lose the authenticated session.
      const result = await call("download_torrent", { id, title: title || null });
      addDownload({
        id,
        title: title || `Раздача ${id}`,
        path: result.path,
        bytes: result.bytes,
        kind: "torrent",
      });
      toast(`.torrent сохранён: ${truncate(result.path, 80)}`, "success", 6000);
    } catch (error) {
      toast(errorInfo(error).message, "error", 6500);
    }
  }

  async function sendTorrent(id, title) {
    const kind = state.config?.torrentClient?.kind;
    if (!kind || kind === "none") {
      toast("Сначала выберите qBittorrent или Transmission в настройках", "info", 5000);
      scrollSettingsCard("settings-card-client");
      return;
    }
    try {
      const message = await call("send_torrent", { id, title: title || null });
      addDownload({
        id,
        title: title || `Раздача ${id}`,
        path: message,
        kind: "client",
      });
      toast(message || "Торрент отправлен в клиент", "success", 5000);
    } catch (error) {
      toast(errorInfo(error).message, "error", 6500);
    }
  }

  async function openMagnet(magnet) {
    try {
      await call("open_magnet", { magnet });
      addDownload({
        title: "Magnet-ссылка",
        path: truncate(magnet, 140),
        kind: "magnet",
      });
      toast("Magnet-ссылка передана системе", "success");
    } catch (error) {
      toast(errorInfo(error).message, "error");
    }
  }

  async function openExternal(url) {
    const value = String(url || "").trim();
    if (!value) return;
    if (value.startsWith("magnet:")) {
      await openMagnet(value);
      return;
    }
    try {
      await call("open_url", { url: value });
    } catch (error) {
      toast(errorInfo(error).message, "error");
    }
  }

  async function openPath(path) {
    try {
      await call("open_path", { path });
    } catch (error) {
      toast(errorInfo(error).message, "error");
    }
  }

  async function openDownloadDir() {
    try {
      await call("open_download_dir");
    } catch (error) {
      toast(errorInfo(error).message, "error");
    }
  }

  /* ------------------------------------------------------------------ */
  /* Topic                                                              */
  /* ------------------------------------------------------------------ */

  function forumTopicUrl(id) {
    let base = state.config?.baseUrl || "https://rutracker.org";
    base = base.replace(/\/+$/, "");
    if (!/\/forum$/.test(base)) base += "/forum";
    return `${base}/viewtopic.php?t=${encodeURIComponent(id)}`;
  }

  async function openTopic(id) {
    const numericId = Number(id);
    if (!Number.isFinite(numericId)) return;
    state.topicId = numericId;
    state.topic = null;
    state.topicStatus = "loading";
    state.topicError = null;
    state.topicTab = "description";
    state.files = null;
    state.filesStatus = "idle";
    state.filesError = null;
    state.commentsStatus = "idle";
    state.commentsError = null;
    setView("topic");
    renderTopicState();
    try {
      const topic = await call("get_topic", { id: numericId, page: 0 });
      if (state.topicId !== numericId) return;
      state.topic = topic;
      state.topicStatus = "ready";
      renderTopicState();
    } catch (error) {
      if (state.topicId !== numericId) return;
      state.topicStatus = "error";
      state.topicError = errorInfo(error);
      renderTopicState();
      toast(state.topicError.message, "error", 6500);
    }
  }

  function renderTopicState() {
    const loading = $("#topic-loading");
    const content = $("#topic-content");
    const category = $("#topic-category");
    if (loading) loading.hidden = state.topicStatus !== "loading";
    if (!content) return;
    if (state.topicStatus === "loading") {
      content.innerHTML = "";
      if (category) category.textContent = "";
      return;
    }
    if (state.topicStatus === "error") {
      const info = state.topicError || { message: "Не удалось открыть раздачу" };
      if (category) category.textContent = "";
      content.innerHTML = `
        <div class="state-card">
          <div class="state-card__icon">${icon("alert")}</div>
          <h3>Раздача не открылась</h3>
          <p>${escapeHtml(info.message)}</p>
          <button class="button button--tonal" type="button" data-action="retry-topic">Повторить</button>
        </div>
      `;
      return;
    }
    if (state.topicStatus === "ready" && state.topic) {
      renderTopic();
    }
  }

  function galleryHtml(topic, poster) {
    const seen = new Set();
    const images = [];
    (topic.images || []).forEach((value) => {
      const safe = safeUrl(value, { image: true });
      if (safe && safe !== poster && !seen.has(safe)) {
        seen.add(safe);
        images.push(safe);
      }
    });
    if (images.length === 0) return "";
    return `
      <div class="gallery" aria-label="Скриншоты раздачи">
        ${images.slice(0, 20).map((url) => `
          <button type="button" data-action="image" data-image="${escapeAttr(url)}" title="Открыть изображение">
            <img src="${escapeAttr(url)}" alt="Скриншот" loading="lazy" referrerpolicy="no-referrer">
          </button>
        `).join("")}
      </div>
    `;
  }

  function mediaInfoHtml(value) {
    if (!value) return "";
    return `
      <details class="media-info">
        <summary>${icon("file")} MediaInfo</summary>
        <pre>${escapeHtml(value)}</pre>
      </details>
    `;
  }

  function commentsHtml(topic) {
    if (state.commentsStatus === "loading") {
      return `<div class="state-card"><div class="state-card__icon">${icon("comment")}</div><h3>Загружаем комментарии…</h3><p>Подождите немного.</p></div>`;
    }
    if (state.commentsStatus === "error") {
      return `<div class="state-card"><div class="state-card__icon">${icon("alert")}</div><h3>Комментарии не загрузились</h3><p>${escapeHtml(state.commentsError?.message || "Ошибка сети")}</p><button class="button button--tonal" type="button" data-action="retry-comments">Повторить</button></div>`;
    }
    const comments = topic.comments || [];
    if (comments.length === 0) {
      return `<div class="state-card"><div class="state-card__icon">${icon("comment")}</div><h3>Комментариев пока нет</h3><p>Будьте первым, кто обсудит эту раздачу на RuTracker.</p></div>`;
    }
    const page = Number(topic.commentsPage || 0);
    const pages = Number(topic.commentsPages || 0);
    return `
      <div class="comments-list">
        ${comments.map((comment) => {
          const avatar = safeUrl(comment.avatar, { image: true });
          const post = safeUrl(comment.postUrl);
          return `
            <article class="comment-card">
              <div class="comment-avatar">${avatar ? `<img src="${escapeAttr(avatar)}" alt="" loading="lazy" referrerpolicy="no-referrer">` : `<span>${escapeHtml(initial(comment.author))}</span>`}</div>
              <div class="comment-body">
                <div class="comment-head">
                  <span class="comment-author">${escapeHtml(comment.author || "Гость")}</span>
                  <span class="comment-date">${escapeHtml(comment.date || "")}</span>
                </div>
                <div class="rich-text">${comment.bodyHtml || ""}</div>
                ${post ? `<a class="comment-link" href="${escapeAttr(post)}" data-external="1">Открыть пост на RuTracker ${icon("external")}</a>` : ""}
              </div>
            </article>
          `;
        }).join("")}
      </div>
      ${pages > 1 ? `
        <div class="comments-more">
          <button class="button button--outlined button--small" type="button" data-action="comments-page" data-comments-page="${Math.max(0, page - 1)}" ${page <= 0 ? "disabled" : ""}>${icon("chevron-left")} Новее</button>
          <span class="tag">Страница ${page + 1} из ${pages}</span>
          <button class="button button--outlined button--small" type="button" data-action="comments-page" data-comments-page="${page + 1}" ${page + 1 >= pages ? "disabled" : ""}>Старее ${icon("chevron-right")}</button>
        </div>
      ` : ""}
    `;
  }

  function filesHtml() {
    if (state.filesStatus === "loading") {
      return `<div class="state-card"><div class="state-card__icon">${icon("file")}</div><h3>Читаем .torrent…</h3><p>Список файлов загружается с RuTracker.</p></div>`;
    }
    if (state.filesStatus === "error") {
      return `<div class="state-card"><div class="state-card__icon">${icon("alert")}</div><h3>Не удалось получить файлы</h3><p>${escapeHtml(state.filesError?.message || "Ошибка сети")}</p><button class="button button--tonal" type="button" data-action="retry-files">Повторить</button></div>`;
    }
    const listing = state.files;
    if (!listing) {
      return `<div class="state-card"><div class="state-card__icon">${icon("file")}</div><h3>Файлы не загружены</h3><p>Откройте вкладку ещё раз, чтобы получить список.</p><button class="button button--tonal" type="button" data-action="retry-files">Загрузить</button></div>`;
    }
    const files = listing.files || [];
    const limit = 1200;
    return `
      <div class="files-summary">
        <span class="tag">${icon("file")}${formatNumber(files.length)} ${plural(files.length, "файл", "файла", "файлов")}</span>
        <span class="tag">${icon("size")}${escapeHtml(formatBytes(listing.totalSize))}</span>
        <span class="tag">${icon("hash")}${escapeHtml(listing.name || "torrent")}</span>
      </div>
      <div class="topic-panel__head">
        <div>
          <h3>Содержимое раздачи</h3>
          <p>${files.length > limit ? `Показаны первые ${limit} файлов из ${formatNumber(files.length)}.` : "Файлы читаются напрямую из .torrent без скачивания."}</p>
        </div>
      </div>
      <table class="files-table">
        <thead><tr><th>Путь</th><th class="file-size">Размер</th></tr></thead>
        <tbody>
          ${files.slice(0, limit).map((file) => `
            <tr>
              <td class="file-path">${icon("file")}<span title="${escapeAttr(file.path)}">${escapeHtml(file.path)}</span></td>
              <td class="file-size">${escapeHtml(formatBytes(file.length))}</td>
            </tr>
          `).join("")}
        </tbody>
      </table>
    `;
  }

  function renderTopic() {
    const topic = state.topic;
    const content = $("#topic-content");
    if (!topic || !content) return;

    const category = $("#topic-category");
    if (category) category.textContent = topic.category || "";

    const poster = safeUrl(topic.poster, { image: true }) || safeUrl((topic.images || [])[0], { image: true });
    const gallery = galleryHtml(topic, poster);
    const hash = topic.hash ? String(topic.hash) : "";
    const magnet = topic.magnet ? String(topic.magnet) : "";
    const commentsCount = topic.comments?.length || 0;
    const tab = state.topicTab;

    content.innerHTML = `
      <article class="topic">
        <div class="topic-hero">
          <div class="topic-poster">
            ${poster
              ? `<img src="${escapeAttr(poster)}" alt="Постер раздачи" referrerpolicy="no-referrer">`
              : `<div class="topic-poster__placeholder">${icon("image")}<span>Без постера</span></div>`}
          </div>
          <div class="topic-info">
            <span class="eyebrow eyebrow--accent">${escapeHtml(topic.category || "RuTracker")}</span>
            <h1>${escapeHtml(topic.title || "Без названия")}</h1>
            <div class="topic-meta">
              ${topic.author ? `<span>Автор: <span class="meta-author">${escapeHtml(topic.author)}</span></span>` : ""}
              ${topic.registered ? `<span>${icon("calendar")} ${escapeHtml(formatDate(topic.registered))}</span>` : ""}
              ${topic.forumId ? `<span>Forum ID ${escapeHtml(topic.forumId)}</span>` : ""}
            </div>
            <div class="topic-stats">
              <span class="stat stat--size">${icon("size")}${escapeHtml(topic.sizeHuman || formatBytes(topic.sizeBytes))}</span>
              <span class="stat stat--seeds">${icon("seed")}${formatNumber(topic.seeds)} сидов</span>
              <span class="stat stat--leeches">${icon("leech")}${formatNumber(topic.leeches)} личей</span>
              <span class="stat">${icon("download")}${formatNumber(topic.downloads)}</span>
            </div>
            <div class="topic-actions">
              <button class="button button--filled" type="button" data-action="download" data-id="${topic.id}" data-title="${escapeAttr(topic.title || "")}">${icon("download")} Скачать .torrent</button>
              <button class="button button--tonal" type="button" data-action="send" data-id="${topic.id}" data-title="${escapeAttr(topic.title || "")}">${icon("send")} В torrent-клиент</button>
              <button class="button button--outlined" type="button" data-action="magnet" data-magnet="${escapeAttr(magnet)}" ${magnet ? "" : "disabled"}>${icon("magnet")} Magnet</button>
              <button class="button button--text" type="button" data-action="open-forum" data-id="${topic.id}">${icon("external")} На сайте</button>
            </div>
            ${hash ? `
              <div class="topic-hash">
                ${icon("hash")}<span title="${escapeAttr(hash)}">${escapeHtml(hash)}</span>
                <button class="icon-button" type="button" data-action="copy" data-copy="${escapeAttr(hash)}" title="Скопировать хеш" aria-label="Скопировать хеш">${icon("copy")}</button>
              </div>
            ` : ""}
          </div>
        </div>

        <div class="topic-tabs" role="tablist" aria-label="Разделы раздачи">
          <button class="topic-tab ${tab === "description" ? "is-active" : ""}" type="button" role="tab" aria-selected="${tab === "description"}" data-action="tab" data-tab="description">${icon("info")} Описание</button>
          <button class="topic-tab ${tab === "files" ? "is-active" : ""}" type="button" role="tab" aria-selected="${tab === "files"}" data-action="tab" data-tab="files">${icon("file")} Файлы</button>
          <button class="topic-tab ${tab === "comments" ? "is-active" : ""}" type="button" role="tab" aria-selected="${tab === "comments"}" data-action="tab" data-tab="comments">${icon("comment")} Комментарии${commentsCount ? ` · ${formatNumber(commentsCount)}` : ""}</button>
        </div>

        <section class="topic-panel" role="tabpanel">
          ${tab === "description" ? `
            ${gallery}
            <div class="rich-text">${topic.descriptionHtml || `<p class="muted">Описание отсутствует.</p>`}</div>
            ${mediaInfoHtml(topic.mediaInfo)}
          ` : tab === "files" ? filesHtml() : commentsHtml(topic)}
        </section>
      </article>
    `;

    content.querySelectorAll(".sp-head").forEach((head) => {
      head.setAttribute("role", "button");
      head.setAttribute("tabindex", "0");
      head.setAttribute("aria-expanded", String(Boolean(head.closest(".sp-wrap")?.classList.contains("is-open"))));
    });
  }

  async function switchTopicTab(tab) {
    if (!state.topic || !["description", "files", "comments"].includes(tab)) return;
    state.topicTab = tab;
    if (tab === "files" && state.filesStatus === "idle") {
      await loadFiles();
      return;
    }
    renderTopic();
  }

  async function loadFiles() {
    if (!state.topic) return;
    const id = state.topic.id;
    state.filesStatus = "loading";
    state.filesError = null;
    renderTopic();
    try {
      const listing = await call("get_torrent_files", { id });
      if (!state.topic || state.topic.id !== id) return;
      state.files = listing;
      state.filesStatus = "ready";
    } catch (error) {
      if (!state.topic || state.topic.id !== id) return;
      state.filesStatus = "error";
      state.filesError = errorInfo(error);
    }
    renderTopic();
  }

  async function loadComments(page) {
    if (!state.topic) return;
    const id = state.topic.id;
    state.commentsStatus = "loading";
    state.commentsError = null;
    state.topicTab = "comments";
    renderTopic();
    try {
      const topic = await call("get_topic", { id, page });
      if (!state.topic || state.topic.id !== id) return;
      state.topic.comments = topic.comments || [];
      state.topic.commentsPage = topic.commentsPage || 0;
      state.topic.commentsPages = topic.commentsPages || 0;
      state.commentsStatus = "idle";
    } catch (error) {
      if (!state.topic || state.topic.id !== id) return;
      state.commentsStatus = "error";
      state.commentsError = errorInfo(error);
    }
    renderTopic();
  }

  async function copyText(text) {
    const value = String(text || "");
    if (!value) return;
    try {
      await navigator.clipboard.writeText(value);
      toast("Скопировано в буфер обмена", "info", 2000);
    } catch {
      const textarea = document.createElement("textarea");
      textarea.value = value;
      textarea.style.position = "fixed";
      textarea.style.opacity = "0";
      document.body.appendChild(textarea);
      textarea.select();
      try {
        document.execCommand("copy");
        toast("Скопировано в буфер обмена", "info", 2000);
      } catch {
        toast("Не удалось скопировать", "error");
      }
      textarea.remove();
    }
  }

  /* ------------------------------------------------------------------ */
  /* Settings                                                           */
  /* ------------------------------------------------------------------ */

  function hydrateSettings() {
    const config = state.config;
    if (!config) return;
    const set = (selector, value) => {
      const element = $(selector);
      if (element) element.value = value == null ? "" : value;
    };
    const check = (selector, value) => {
      const element = $(selector);
      if (element) element.checked = Boolean(value);
    };

    check("#settings-remember", config.rememberCredentials);
    set("#settings-base-url", config.baseUrl);
    set("#settings-download-dir", config.downloadDir);
    set("#settings-theme-source-select", config.theme?.source || "auto");
    set("#settings-theme-mode", config.theme?.mode || "auto");
    set("#settings-theme-file", config.theme?.customFile || "");

    check("#settings-proxy-enabled", config.proxy?.enabled);
    set("#settings-proxy-kind", config.proxy?.kind || "http");
    set("#settings-proxy-host", config.proxy?.host || "");
    set("#settings-proxy-port", config.proxy?.port || 8080);
    set("#settings-proxy-user", config.proxy?.username || "");
    set("#settings-proxy-password", "");

    set("#settings-client-kind", config.torrentClient?.kind || "none");
    set("#settings-client-url", config.torrentClient?.url || "http://127.0.0.1:8080");
    set("#settings-client-user", config.torrentClient?.username || "admin");
    set("#settings-client-password", "");

    const version = $("#settings-version");
    if (version) version.textContent = `RuTracker Desktop ${state.appVersion || ""} · Tauri 2 · Rust`;
    toggleProxyFields();
    toggleClientFields();
    const result = $("#settings-client-result");
    if (result) {
      result.textContent = "";
      result.className = "inline-status";
    }
    state.settingsBaseline = settingsFingerprint();
    renderDirty();
  }

  function toggleProxyFields() {
    const enabled = Boolean($("#settings-proxy-enabled")?.checked);
    const fields = $("#proxy-fields");
    if (fields) fields.classList.toggle("is-disabled", !enabled);
    ["#settings-proxy-kind", "#settings-proxy-host", "#settings-proxy-port", "#settings-proxy-user", "#settings-proxy-password"]
      .forEach((selector) => {
        const element = $(selector);
        if (element) element.disabled = !enabled;
      });
  }

  function applyProxyPreset() {
    const enabled = $("#settings-proxy-enabled");
    if (enabled) enabled.checked = true;
    const set = (selector, value) => {
      const element = $(selector);
      if (element) element.value = value;
    };
    set("#settings-proxy-kind", "https");
    set("#settings-proxy-host", "ps1.blockme.site");
    set("#settings-proxy-port", "443");
    set("#settings-proxy-user", "");
    set("#settings-proxy-password", "");
    set("#settings-base-url", "https://rutracker.org");
    toggleProxyFields();
    renderDirty();
    toast(
      "Подставлен HTTPS-прокси официального плагина и адрес rutracker.org. Нажмите «Сохранить».",
      "info",
      8000
    );
  }

  function toggleClientFields() {
    const kind = $("#settings-client-kind")?.value || "none";
    const enabled = kind !== "none";
    ["#settings-client-url", "#settings-client-user", "#settings-client-password"]
      .forEach((selector) => {
        const element = $(selector);
        if (element) element.disabled = !enabled;
      });
    const test = $("#settings-test-client");
    if (test) test.disabled = !enabled;
  }

  function collectSettings() {
    const base = clone(state.config) || {};
    const proxyEnabled = Boolean($("#settings-proxy-enabled")?.checked);
    const port = Number.parseInt($("#settings-proxy-port")?.value || "0", 10) || 0;
    const kind = $("#settings-client-kind")?.value || "none";
    const customFile = $("#settings-theme-file")?.value.trim() || null;
    return {
      ...base,
      baseUrl: $("#settings-base-url")?.value.trim() || "https://rutracker.org",
      downloadDir: $("#settings-download-dir")?.value.trim() || "",
      rememberCredentials: Boolean($("#settings-remember")?.checked),
      proxy: {
        enabled: proxyEnabled,
        kind: $("#settings-proxy-kind")?.value || "http",
        host: $("#settings-proxy-host")?.value.trim() || "",
        port,
        username: $("#settings-proxy-user")?.value.trim() || "",
      },
      torrentClient: {
        kind,
        url: $("#settings-client-url")?.value.trim() || "http://127.0.0.1:8080",
        username: $("#settings-client-user")?.value.trim() || "admin",
      },
      theme: {
        ...(base.theme || {}),
        source: $("#settings-theme-source-select")?.value || "auto",
        mode: $("#settings-theme-mode")?.value || "auto",
        customFile,
      },
      onlySeeded: base.onlySeeded !== false,
      minSeeds: Number(base.minSeeds || 0),
    };
  }

  function settingsFingerprint() {
    return JSON.stringify({
      config: collectSettings(),
      proxyPassword: $("#settings-proxy-password")?.value || "",
      torrentPassword: $("#settings-client-password")?.value || "",
    });
  }

  function renderDirty() {
    const hint = $("#settings-dirty");
    if (!hint) return;
    const dirty = settingsFingerprint() !== state.settingsBaseline;
    hint.textContent = dirty ? "Изменения не сохранены" : "Все изменения сохранены";
    hint.classList.toggle("is-dirty", dirty);
    // Keep the viewport clear while the form matches the saved configuration.
    // The bar slides in as soon as anything changes.
    const bar = document.querySelector(".settings-savebar");
    if (bar) bar.hidden = !dirty;
  }

  async function saveSettings(event) {
    event.preventDefault();
    if (!state.config) {
      toast("Настройки ещё не загружены", "warning");
      return;
    }
    const config = collectSettings();
    const proxyPassword = $("#settings-proxy-password")?.value || null;
    const torrentPassword = $("#settings-client-password")?.value || null;
    const oldBase = state.config.baseUrl;
    const saveButton = $("#settings-save");
    if (saveButton) saveButton.disabled = true;

    try {
      const result = await call("save_settings", {
        config,
        proxyPassword: proxyPassword || null,
        torrentPassword: torrentPassword || null,
      });
      state.config = result.config;
      applyTheme(result.theme);
      hydrateSettings();
      renderSession();
      renderThemeInfo();
      toast(result.message || "Настройки сохранены", "success");
      if (oldBase !== result.config.baseUrl || state.categories.length === 0) {
        loadCategories(true);
      }
    } catch (error) {
      toast(errorInfo(error).message, "error", 6500);
    } finally {
      if (saveButton) saveButton.disabled = false;
    }
  }

  function resetSettings() {
    hydrateSettings();
    toast("Изменения отменены", "info", 2200);
  }

  async function testTorrentClient() {
    const kind = $("#settings-client-kind")?.value || "none";
    if (kind === "none") {
      toast("Выберите qBittorrent или Transmission", "info");
      return;
    }
    const resultNode = $("#settings-client-result");
    if (resultNode) {
      resultNode.textContent = "Проверяем…";
      resultNode.className = "inline-status";
    }
    const config = {
      kind,
      url: $("#settings-client-url")?.value.trim() || "",
      username: $("#settings-client-user")?.value.trim() || "",
    };
    try {
      const result = await call("test_torrent_client", {
        config,
        password: $("#settings-client-password")?.value || null,
      });
      if (resultNode) {
        resultNode.textContent = result.message || (result.ok ? "Соединение установлено" : "Не удалось подключиться");
        resultNode.className = `inline-status ${result.ok ? "is-ok" : "is-error"}`;
      }
      toast(result.message || (result.ok ? "Соединение установлено" : "Не удалось подключиться"), result.ok ? "success" : "error", 5000);
    } catch (error) {
      const info = errorInfo(error);
      if (resultNode) {
        resultNode.textContent = info.message;
        resultNode.className = "inline-status is-error";
      }
      toast(info.message, "error", 5500);
    }
  }

  function scrollSettingsCard(id) {
    setView("settings");
    window.requestAnimationFrame(() => {
      const card = document.getElementById(id);
      if (card) card.scrollIntoView({ behavior: "smooth", block: "start" });
    });
  }

  /* ------------------------------------------------------------------ */
  /* Navigation                                                         */
  /* ------------------------------------------------------------------ */

  function setView(view) {
    if (!VIEW_META[view]) view = "search";
    state.view = view;
    const meta = VIEW_META[view];
    $$(".view").forEach((element) => {
      element.classList.toggle("is-active", element.id === `view-${view}`);
    });
    $$(".rail-item").forEach((element) => {
      const active = element.dataset.view === meta.nav;
      element.classList.toggle("is-active", active);
      if (active) element.setAttribute("aria-current", "page");
      else element.removeAttribute("aria-current");
    });
    const eyebrow = $("#page-eyebrow");
    if (eyebrow) eyebrow.textContent = meta.eyebrow;
    const title = $("#page-title");
    if (title) title.textContent = meta.title;
    document.title = `${meta.title} — RuTracker Desktop`;
    const content = $("#content");
    if (content) content.scrollTop = 0;
    if (view === "downloads") renderDownloads();
    if (view === "settings") {
      renderSession();
      renderThemeInfo();
    }
  }

  /* ------------------------------------------------------------------ */
  /* Bootstrap                                                          */
  /* ------------------------------------------------------------------ */

  async function bootstrap() {
    try {
      const data = await call("bootstrap");
      state.config = data.config;
      state.session = data.session;
      state.categories = Array.isArray(data.categories) ? data.categories : [];
      state.appVersion = data.appVersion || "";
      if (data.theme) applyTheme(data.theme);
      hydrateSearchDefaults();
      hydrateSettings();
      renderSession();
      renderThemeInfo();
      if (data.notice) toast(data.notice, "warning", 8000);
      if (!state.categories.length) loadCategories(false);
      if (state.session?.authenticated) verifySession();
      subscribeTheme();
      subscribeBrowserLogin();
      setView("search");
    } catch (error) {
      const info = errorInfo(error);
      toast(info.message, "error", 12000);
      const subtitle = $("#results-subtitle");
      if (subtitle) subtitle.textContent = info.message;
      renderSession();
    }
  }

  /* ------------------------------------------------------------------ */
  /* Event wiring                                                       */
  /* ------------------------------------------------------------------ */

  function isTypingTarget(target) {
    if (!target) return false;
    const tag = target.tagName;
    return tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT" || target.isContentEditable;
  }

  function wireEvents() {
    document.addEventListener("click", (event) => {
      const viewButton = event.target.closest("[data-view]");
      if (viewButton) {
        setView(viewButton.dataset.view);
        return;
      }
      const closeButton = event.target.closest("[data-close-dialog]");
      if (closeButton) {
        const dialog = document.getElementById(closeButton.dataset.closeDialog);
        dialog?.close();
      }
    });

    $$(".dialog").forEach((dialog) => {
      dialog.addEventListener("click", (event) => {
        if (event.target !== dialog) return;
        if (dialog.id === "image-dialog" || dialog.id === "confirm-dialog") return;
        dialog.close();
      });
    });

    $("#search-form")?.addEventListener("submit", (event) => {
      event.preventDefault();
      runSearch(0);
    });

    $("#filter-toggle")?.addEventListener("click", () => {
      setFiltersOpen(!state.filtersOpen);
    });

    ["#filter-category", "#filter-sort", "#filter-time", "#filter-seeded"].forEach((selector) => {
      $(selector)?.addEventListener("change", () => {
        renderFilterBadges();
        saveSearchSettings();
      });
    });
    $("#filter-min-seeds")?.addEventListener("input", () => {
      renderFilterBadges();
      saveSearchSettings();
    });

    $$(".segmented__item[data-order]").forEach((button) => {
      button.addEventListener("click", () => {
        state.order = button.dataset.order === "asc" ? "asc" : "desc";
        $$(".segmented__item[data-order]").forEach((item) => {
          item.setAttribute("aria-pressed", String(item === button));
        });
        renderFilterBadges();
        saveSearchSettings();
      });
    });

    $("#filters-reset")?.addEventListener("click", resetFilters);
    $("#search-empty-action")?.addEventListener("click", (event) => {
      const action = event.currentTarget.dataset.action;
      if (action === "login") openLogin();
      else if (action === "browser-login") browserLogin();
      else if (action === "reset") {
        resetFilters();
        runSearch(0);
      } else {
        runSearch(0);
      }
    });
    $("#refresh-search")?.addEventListener("click", () => {
      if (state.searchStatus === "loading") return;
      runSearch(state.search?.page || 0);
    });

    $("#results")?.addEventListener("click", (event) => {
      const button = event.target.closest("[data-action]");
      if (!button) return;
      handleResultAction(button.dataset.action, Number(button.dataset.id), button.dataset.title || "");
    });

    $("#pagination")?.addEventListener("click", (event) => {
      const button = event.target.closest("[data-page]");
      if (!button || button.disabled) return;
      const page = Number(button.dataset.page);
      if (Number.isFinite(page) && page >= 0) runSearch(page);
    });

    $("#topic-back")?.addEventListener("click", () => setView("search"));

    $("#topic-content")?.addEventListener("click", (event) => {
      const spoilerHead = event.target.closest(".sp-head");
      if (spoilerHead) {
        const wrap = spoilerHead.closest(".sp-wrap");
        if (wrap) {
          const open = wrap.classList.toggle("is-open");
          spoilerHead.setAttribute("aria-expanded", String(open));
        }
        event.preventDefault();
        return;
      }
      const richImage = event.target.closest(".rich-text img");
      if (richImage) {
        event.preventDefault();
        openImage(richImage.currentSrc || richImage.src);
        return;
      }
      const link = event.target.closest("a[href]");
      if (link) {
        event.preventDefault();
        openExternal(link.getAttribute("href"));
        return;
      }
      const button = event.target.closest("[data-action]");
      if (!button) return;
      const action = button.dataset.action;
      if (action === "tab") switchTopicTab(button.dataset.tab);
      else if (action === "download") downloadTorrent(Number(button.dataset.id), button.dataset.title || "");
      else if (action === "send") sendTorrent(Number(button.dataset.id), button.dataset.title || "");
      else if (action === "magnet") openMagnet(button.dataset.magnet || "");
      else if (action === "open-forum") openExternal(forumTopicUrl(button.dataset.id));
      else if (action === "copy") copyText(button.dataset.copy || "");
      else if (action === "image") openImage(button.dataset.image || "");
      else if (action === "retry-topic") openTopic(state.topicId);
      else if (action === "retry-files") loadFiles();
      else if (action === "retry-comments") loadComments(state.topic?.commentsPage || 0);
      else if (action === "comments-page") loadComments(Number(button.dataset.commentsPage || 0));
    });

    $("#account-button")?.addEventListener("click", () => {
      if (state.session?.authenticated) scrollSettingsCard("settings-card-account");
      else openLogin();
    });
    $("#login-top")?.addEventListener("click", () => {
      if (state.session?.authenticated) scrollSettingsCard("settings-card-account");
      else openLogin();
    });

    $("#login-form")?.addEventListener("submit", submitLogin);
    $("#login-browser")?.addEventListener("click", browserLogin);
    $("#login-import")?.addEventListener("click", importFirefoxSession);
    $("#login-dialog")?.addEventListener("close", () => {
      if (state.browserLoginBusy) cancelBrowserLogin();
    });
    $("#login-password-toggle")?.addEventListener("click", () => {
      const input = $("#login-password");
      if (!input) return;
      const visible = input.type === "text";
      input.type = visible ? "password" : "text";
      const button = $("#login-password-toggle");
      if (button) {
        button.title = visible ? "Показать пароль" : "Скрыть пароль";
        button.setAttribute("aria-label", button.title);
        button.innerHTML = icon(visible ? "eye" : "lock");
      }
    });

    $("#theme-quick")?.addEventListener("click", cycleTheme);
    $("#settings-refresh-theme")?.addEventListener("click", refreshTheme);
    $("#settings-form")?.addEventListener("submit", saveSettings);
    $("#settings-form")?.addEventListener("input", renderDirty);
    $("#settings-form")?.addEventListener("change", renderDirty);
    $("#settings-reset")?.addEventListener("click", resetSettings);
    $("#settings-proxy-enabled")?.addEventListener("change", toggleProxyFields);
    $("#settings-proxy-preset")?.addEventListener("click", applyProxyPreset);
    $("#settings-client-kind")?.addEventListener("change", toggleClientFields);
    $("#settings-test-client")?.addEventListener("click", testTorrentClient);
    $("#settings-login")?.addEventListener("click", openLogin);
    $("#settings-logout")?.addEventListener("click", logout);
    $("#settings-open-dir")?.addEventListener("click", openDownloadDir);
    $("#open-downloads-dir")?.addEventListener("click", openDownloadDir);

    $("#downloads-list")?.addEventListener("click", (event) => {
      const button = event.target.closest("[data-download-action]");
      if (!button) return;
      const index = Number(button.dataset.index);
      const entry = state.downloads[index];
      if (!entry) return;
      const action = button.dataset.downloadAction;
      if (action === "folder" && entry.path) {
        const separator = entry.path.lastIndexOf("/");
        openPath(separator > 0 ? entry.path.slice(0, separator) : entry.path);
      } else if (action === "send" && entry.id) sendTorrent(entry.id, entry.title);
      else if (action === "topic" && entry.id) openTopic(entry.id);
      else if (action === "remove") {
        state.downloads.splice(index, 1);
        saveDownloads();
        renderDownloads();
      }
    });

    $("#clear-downloads")?.addEventListener("click", async () => {
      if (state.downloads.length === 0) return;
      const confirmed = await askConfirm(
        "Очистить историю?",
        "Скачанные файлы останутся на диске. Удалится только локальный список.",
        "Очистить"
      );
      if (!confirmed) return;
      state.downloads = [];
      saveDownloads();
      renderDownloads();
      toast("История загрузок очищена", "info");
    });

    $("#topic-content")?.addEventListener("keydown", (event) => {
      if (event.key !== "Enter" && event.key !== " ") return;
      const head = event.target.closest(".sp-head");
      if (!head) return;
      event.preventDefault();
      head.click();
    });

    document.addEventListener("keydown", (event) => {
      if (event.key === "Escape" && state.filtersOpen) {
        setFiltersOpen(false);
        return;
      }
      const openDialog = $("dialog[open]");
      if (openDialog) return;
      if (event.key === "/" && !isTypingTarget(event.target) && !event.metaKey && !event.ctrlKey && !event.altKey) {
        event.preventDefault();
        setView("search");
        $("#search-input")?.focus();
        return;
      }
      if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "k") {
        event.preventDefault();
        setView("search");
        $("#search-input")?.focus();
        return;
      }
      if (event.altKey && !isTypingTarget(event.target)) {
        if (event.key === "1") {
          event.preventDefault();
          setView("search");
        } else if (event.key === "2") {
          event.preventDefault();
          setView("downloads");
        } else if (event.key === "3") {
          event.preventDefault();
          setView("settings");
        }
      }
    });
  }

  /* ------------------------------------------------------------------ */
  /* Start                                                              */
  /* ------------------------------------------------------------------ */

  document.addEventListener("DOMContentLoaded", () => {
    wireEvents();
    renderDownloads();
    renderSearchState();
    setView("search");
    bootstrap();
  });
})();
