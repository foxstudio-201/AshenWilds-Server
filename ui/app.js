(function () {
  const hasNativeIpc = typeof window.ipc !== 'undefined' && typeof window.ipc.postMessage === 'function';
  const winControls = document.getElementById('win-controls');
  if (!hasNativeIpc) {
    winControls.classList.add('hidden');
  } else {
    const titlebar = document.getElementById('custom-titlebar');
    titlebar.addEventListener('mousedown', (e) => {
      if (e.button !== 0 || e.target.closest('button')) return;
      if (e.detail === 2) {
        window.ipc.postMessage('maximize');
      } else {
        window.ipc.postMessage('drag');
      }
    });
    document.getElementById('win-min').addEventListener('click', () => window.ipc.postMessage('minimize'));
    document.getElementById('win-max').addEventListener('click', () => window.ipc.postMessage('maximize'));
    document.getElementById('win-close').addEventListener('click', () => window.ipc.postMessage('close'));
  }

  const state = {
    status: 'stopped',
    syncing: false,
    config: null,
    logs: [],
    history: [],
    players: [],
    activeMetric: 'tps',
    pausedMetrics: false,
    onlyErrors: false,
    onlyChat: false,
    searchQuery: '',
    cmdHistory: [],
    cmdCursor: -1,
    shownDigits: '',
  };

  const urlParams = new URLSearchParams(location.hash.slice(1));
  let panelToken = urlParams.get('token') || sessionStorage.getItem('aw_panel_token') || '';
  if (urlParams.get('token')) {
    sessionStorage.setItem('aw_panel_token', panelToken);
    history.replaceState(null, '', location.pathname);
  }

  const login = document.getElementById('login');
  const logout = document.getElementById('logout');
  let gameDomain = '', panelDomain = '', publicIp = '', managed = false;
  let connected = false;
  login.addEventListener('cancel', (event) => event.preventDefault());
  logout.onclick = () => {
    sessionStorage.removeItem('aw_panel_token');
    location.reload();
  };
  document.getElementById('login-form').onsubmit = async (event) => {
    event.preventDefault();
    const field = document.getElementById('login-key');
    panelToken = field.value.trim();
    field.value = '';
    await refreshInitialState();
  };

  function authHeaders() {
    const h = { 'content-type': 'application/json' };
    if (panelToken) h['authorization'] = 'Bearer ' + panelToken;
    return h;
  }

  async function api(path, method = 'GET', body = null) {
    const opts = { method, headers: authHeaders() };
    if (body !== null) opts.body = JSON.stringify(body);
    const res = await fetch(path, opts);
    if (res.status === 401) {
      document.getElementById('login-error').textContent = panelToken ? 'Check your access token and try again.' : '';
      sessionStorage.removeItem('aw_panel_token');
      panelToken = '';
      if (!login.open) login.showModal();
      throw new Error('Sign in to continue');
    }
    if (!res.ok) {
      const text = await res.text();
      throw new Error(text || ('HTTP ' + res.status));
    }
    return res.json();
  }

  function createCustomSelect(rootEl, options, onChange) {
    const btn = rootEl.querySelector('.u031-btn');
    const list = rootEl.querySelector('.u031-list');
    const hl = rootEl.querySelector('.u031-hl');
    const uid = 'u031-' + Math.random().toString(36).slice(2, 7);
    list.id = uid;
    btn.setAttribute('aria-controls', uid);

    let sel = 0;
    let act = 0;

    const items = options.map((opt, idx) => {
      const li = document.createElement('li');
      li.className = 'u031-o';
      li.id = `${uid}-${idx}`;
      li.setAttribute('role', 'option');
      li.setAttribute('aria-selected', String(idx === 0));
      li.innerHTML =
        `<span class="u031-flag" style="--c:${opt.color}" aria-hidden="true">${opt.code}</span>` +
        `<span>${opt.label}</span>` +
        (opt.sub ? `<small>${opt.sub}</small>` : '') +
        `<svg class="u031-ck" viewBox="0 0 18 18" aria-hidden="true"><path d="M4 9.5l3.5 3.5L14 6"/></svg>`;
      li.addEventListener('pointermove', () => {
        if (act !== idx) { act = idx; mark(); }
      });
      li.addEventListener('click', (e) => {
        e.stopPropagation();
        choose(idx, true);
      });
      list.appendChild(li);
      return li;
    });

    function mark() {
      hl.style.setProperty('--i', act);
      list.setAttribute('aria-activedescendant', items[act].id);
    }

    function open() {
      document.querySelectorAll('.u031-select.is-open').forEach((other) => {
        if (other !== rootEl) {
          other.classList.remove('is-open');
          other.querySelector('.u031-btn').setAttribute('aria-expanded', 'false');
          other.querySelector('.u031-list').classList.remove('is-open');
        }
      });
      rootEl.classList.add('is-open');
      btn.setAttribute('aria-expanded', 'true');
      list.classList.add('is-open');
      act = sel;
      mark();
      list.focus({ preventScroll: true });
    }

    function close(refocus) {
      rootEl.classList.remove('is-open');
      btn.setAttribute('aria-expanded', 'false');
      list.classList.remove('is-open');
      if (refocus) btn.focus({ preventScroll: true });
    }

    function choose(idx, emit) {
      if (idx < 0 || idx >= options.length) return;
      sel = idx;
      const o = options[idx];
      rootEl.dataset.value = o.value;
      items.forEach((li, k) => li.setAttribute('aria-selected', String(k === idx)));
      const flag = btn.querySelector('.u031-flag');
      flag.textContent = o.code;
      flag.style.setProperty('--c', o.color);
      btn.querySelector('.u031-v b').textContent = o.label;
      const small = btn.querySelector('.u031-v small');
      if (small) small.textContent = o.sub || '';
      if (emit) {
        const v = btn.querySelector('.u031-v');
        if (v.animate) v.animate([{ transform: 'translateY(6px)', opacity: 0 }, { transform: 'none', opacity: 1 }], { duration: 320, easing: 'cubic-bezier(.34,1.45,.64,1)' });
        close(true);
        if (onChange) onChange(o.value);
      }
    }

    btn.addEventListener('click', (e) => {
      e.stopPropagation();
      list.classList.contains('is-open') ? close(true) : open();
    });
    btn.addEventListener('keydown', (e) => {
      if (e.key === 'ArrowDown' || e.key === 'ArrowUp' || e.key === 'Enter' || e.key === ' ') {
        e.preventDefault();
        open();
      }
    });
    list.addEventListener('keydown', (e) => {
      if (e.key === 'ArrowDown') { e.preventDefault(); act = Math.min(items.length - 1, act + 1); mark(); }
      else if (e.key === 'ArrowUp') { e.preventDefault(); act = Math.max(0, act - 1); mark(); }
      else if (e.key === 'Home') { e.preventDefault(); act = 0; mark(); }
      else if (e.key === 'End') { e.preventDefault(); act = items.length - 1; mark(); }
      else if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); choose(act, true); }
      else if (e.key === 'Escape' || e.key === 'Tab') { close(e.key === 'Escape'); }
    });
    document.addEventListener('click', (e) => {
      if (!rootEl.contains(e.target) && list.classList.contains('is-open')) close(false);
    });

    return {
      setValue(val) {
        const idx = options.findIndex((o) => o.value === val);
        choose(idx >= 0 ? idx : 0, false);
      },
      getValue() {
        return rootEl.dataset.value;
      },
    };
  }

  function createStretchySwitch(rowEl) {
    const btn = rowEl.querySelector('.u013-sw');
    const hidden = rowEl.querySelector('input[type="hidden"]');
    let on = false;
    let timer = 0;
    const rm = window.matchMedia('(prefers-reduced-motion: reduce)').matches;

    function set(val, animate) {
      on = Boolean(val);
      rowEl.classList.toggle('is-on', on);
      btn.setAttribute('aria-checked', String(on));
      if (hidden) hidden.value = String(on);
      if (animate && !rm) {
        rowEl.classList.add('is-stretch');
        clearTimeout(timer);
        timer = setTimeout(() => rowEl.classList.remove('is-stretch'), 160);
      }
    }
    btn.addEventListener('click', () => set(!on, true));
    return { set, get: () => on };
  }

  const gameModeSelect = createCustomSelect(
    document.getElementById('game-mode-select'),
    [
      { value: 'survival', code: 'SV', label: 'Survival', sub: 'Gather, craft & survive', color: 'linear-gradient(140deg,#119C72,#0EA5E9)' },
      { value: 'creative', code: 'CR', label: 'Creative', sub: 'Unlimited blocks & flight', color: 'linear-gradient(140deg,#7B61FF,#3D8BFF)' },
      { value: 'adventure', code: 'AD', label: 'Adventure', sub: 'Explore protected worlds', color: 'linear-gradient(140deg,#D6731E,#E5484D)' },
    ],
    (val) => {
      const form = document.getElementById('settings-form');
      form.elements.namedItem('game_mode').value = val;
    }
  );

  const consoleModeSelect = createCustomSelect(
    document.getElementById('console-mode-select'),
    [
      { value: 'command', code: 'CMD', label: 'Command', sub: 'Raw stdin', color: 'linear-gradient(140deg,#7B61FF,#3D8BFF)' },
      { value: 'chat', code: 'SAY', label: 'Chat', sub: 'Broadcast', color: 'linear-gradient(140deg,#119C72,#22C3A6)' },
    ],
    (val) => {
      const inp = document.getElementById('console-input');
      inp.placeholder = val === 'chat'
        ? 'Broadcast message to all players ([Server] ...)'
        : 'Enter server command (e.g. save, kick Alex, say Hello)...';
    }
  );

  const swApp = createStretchySwitch(document.getElementById('sw-app-updates'));
  const swAutoSync = createStretchySwitch(document.getElementById('sw-auto-sync'));
  const swAutoRestart = createStretchySwitch(document.getElementById('sw-auto-restart'));
  const swJsonTelemetry = createStretchySwitch(document.getElementById('sw-json-telemetry'));

  const toastStack = document.getElementById('toast-stack');
  const toasts = [];
  function showToast(message, isError = false) {
    message = presentMessage(message);
    const el = document.createElement('div');
    el.className = 'u435-t' + (isError ? ' is-err' : '');
    el.setAttribute('role', 'status');
    el.innerHTML =
      '<span class="u435-ic" aria-hidden="true"><svg viewBox="0 0 24 24">' +
      (isError ? '<path d="M12 8v5M12 16.5h.01"/>' : '<path d="m6 12.5 4 4 8-9"/>') +
      '</svg></span><span class="u435-tx"></span>' +
      '<button type="button" class="u435-x" aria-label="Dismiss">&times;</button>' +
      '<span class="u435-pb" aria-hidden="true"><i></i></span>';
    el.querySelector('.u435-tx').textContent = message;
    const item = { el, gone: false };
    el.querySelector('.u435-x').onclick = () => dismissToast(item);
    toasts.push(item);
    toastStack.appendChild(el);
    layoutToasts();
    item.timer = setTimeout(() => dismissToast(item), 4000);
  }
  function dismissToast(item) {
    if (item.gone) return;
    item.gone = true;
    clearTimeout(item.timer);
    item.el.style.setProperty('--o', '0');
    item.el.style.setProperty('--y', '20px');
    setTimeout(() => item.el.remove(), 300);
    layoutToasts();
  }
  function layoutToasts() {
    const live = toasts.filter((t) => !t.gone);
    live.forEach((t, idx) => {
      const rev = live.length - 1 - idx;
      t.el.style.setProperty('--y', (-rev * 12) + 'px');
      t.el.style.setProperty('--s', (1 - rev * 0.05).toFixed(3));
      t.el.style.setProperty('--o', rev < 3 ? '1' : '0');
      t.el.style.zIndex = String(20 - rev);
    });
  }

  const themeToggle = document.getElementById('theme-toggle');
  function applyTheme(dark) {
    document.documentElement.setAttribute('data-theme', dark ? 'dark' : 'light');
    themeToggle.setAttribute('aria-checked', String(dark));
    localStorage.setItem('aw_theme', dark ? 'dark' : 'light');
  }
  applyTheme(localStorage.getItem('aw_theme') !== 'light');
  themeToggle.addEventListener('click', () => {
    applyTheme(themeToggle.getAttribute('aria-checked') !== 'true');
  });

  const viewTitles = {
    performance: ['Performance', 'Compare tick time with the time available for each update.'],
    access: ['Access', 'Manage the whitelist, bans and operator rights.'],
    network: ['Network', 'Connect players and set up your VPS domains.'],
    overview: ['Overview', 'Performance and recent activity'],
    console: ['Console & Chat', 'Follow this session, run commands and talk to players.'],
    players: ['Players', 'Manage players in this world.'],
    files: ['Files', 'Manage worlds, mods and backups.'],
    updates: ['Updates', 'Keep your server files up to date.'],
    settings: ['Settings', 'Manage this world, network access and automatic updates.'],
  };

  const navTabs = Array.from(document.querySelectorAll('.u039-tab'));
  const navPill = document.getElementById('nav-pill');
  function selectView(name) {
    navTabs.forEach((btn, idx) => {
      const active = btn.dataset.view === name;
      btn.setAttribute('aria-selected', String(active));
      if (active) navPill.style.transform = `translateY(${idx * 44}px)`;
    });
    document.querySelectorAll('.view').forEach((v) => {
      v.classList.toggle('active', v.id === 'view-' + name);
    });
    if (name === 'files') showFolder();
    if (name === 'overview') {
      const recent = document.getElementById('mini-console');
      recent.scrollTop = recent.scrollHeight;
    }
    if (name === 'performance' && state.history.length) renderTiming(state.history[state.history.length-1]);
    if (name === 'console') {
      const pane = document.getElementById('console-viewport');
      pane.scrollTop = pane.scrollHeight;
    }
    document.querySelector('.main').scrollTop = 0;
    const meta = viewTitles[name] || viewTitles.overview;
    document.getElementById('view-title').textContent = meta[0];
    document.getElementById('view-subtitle').textContent = meta[1];
  }
  navTabs.forEach((btn) => btn.addEventListener('click', () => selectView(btn.dataset.view)));
  document.querySelectorAll('[data-jump]').forEach((b) => b.addEventListener('click', () => selectView(b.dataset.jump)));
  selectView('overview');

  function formatUptime(secs) {
    const h = String(Math.floor(secs / 3600)).padStart(2, '0');
    const m = String(Math.floor((secs % 3600) / 60)).padStart(2, '0');
    const s = String(secs % 60).padStart(2, '0');
    return `${h}:${m}:${s}`;
  }

  function renderStatus(status) {
    state.status = status;
    const labelMap = { stopped: 'Offline', starting: 'Starting...', running: 'Online', stopping: 'Stopping...', crashed: 'Crashed' };
    const text = state.syncing ? 'Updating…' : labelMap[status] || status;
    document.getElementById('status-card').dataset.status = status;
    document.getElementById('status-label').textContent = text;
    document.getElementById('tb-status').dataset.status = status;
    document.getElementById('tb-status-text').textContent = text;
    const running = status === 'running' || status === 'starting';
    const busy = state.syncing || running || status === 'stopping';
    document.getElementById('btn-start').disabled = busy;
    document.getElementById('btn-sync').disabled = busy || checking;
    byId('sync-help').textContent = running ? 'Stop the server before syncing. You can check for updates while it runs.' : 'Your worlds, mods and backups stay in place.';
    fileAccess();
    document.getElementById('btn-check').disabled = state.syncing || checking;
    document.getElementById('btn-restart').disabled = !running;
    document.getElementById('btn-stop').disabled = !running;
  }

  function renderDigits(str) {
    const numEl = document.getElementById('m098-num');
    const same = state.shownDigits.replace(/\d/g, '0') === str.replace(/\d/g, '0');
    if (!same) {
      numEl.innerHTML = '';
      str.split('').forEach((ch, i) => {
        const s = document.createElement('span');
        if (/\d/.test(ch)) {
          s.className = 'u098-col';
          s.style.setProperty('--d', ch);
          s.style.setProperty('--i', i);
          s.innerHTML = '<span>0</span><span>1</span><span>2</span><span>3</span><span>4</span><span>5</span><span>6</span><span>7</span><span>8</span><span>9</span>';
        } else {
          s.className = 'u098-sym' + (/[%a-zA-Z]/.test(ch) ? ' sm' : '');
          s.textContent = ch;
        }
        numEl.appendChild(s);
      });
    } else {
      const cols = numEl.querySelectorAll('.u098-col');
      let j = 0;
      str.split('').forEach((ch) => {
        if (/\d/.test(ch) && cols[j]) {
          cols[j].style.setProperty('--d', ch);
          j++;
        }
      });
    }
    state.shownDigits = str;
    numEl.setAttribute('aria-label', str);
  }

  function renderSparkline(values, minVal, maxVal) {
    const line = document.getElementById('m098-line');
    const area = document.getElementById('m098-area');
    const dot = document.getElementById('m098-dot');
    const W = 380, H = 128;
    const pts = values.length ? values : [0, 0];
    const lo = minVal;
    const hi = Math.max(maxVal, lo + 1);
    const step = pts.length > 1 ? (W - 20) / (pts.length - 1) : 0;
    const coords = pts.map((v, i) => {
      const x = 10 + i * step;
      const ratio = Math.max(0, Math.min(1, (v - lo) / (hi - lo)));
      const y = H - 14 - ratio * (H - 30);
      return [x, y];
    });
    const d = coords.map((p, i) => (i === 0 ? `M${p[0].toFixed(1)},${p[1].toFixed(1)}` : `L${p[0].toFixed(1)},${p[1].toFixed(1)}`)).join(' ');
    const last = coords[coords.length - 1];
    line.setAttribute('d', d);
    area.setAttribute('d', `${d} L${last[0].toFixed(1)},${H} L${coords[0][0].toFixed(1)},${H} Z`);
    dot.setAttribute('cx', last[0].toFixed(1));
    dot.setAttribute('cy', last[1].toFixed(1));
  }

  function renderMetrics(m) {
    if (!m) return;
    document.getElementById('uptime-label').textContent = formatUptime(m.uptime_secs || 0);
    document.getElementById('kpi-mspt').textContent = `${(m.mspt || 0).toFixed(1)} ms`;
    const maxP = state.config ? state.config.max_players : 20;
    document.getElementById('kpi-players').textContent = `${state.players.length} / ${maxP}`;
    document.getElementById('nav-player-count').textContent = String(state.players.length);
    document.getElementById('kpi-chunks').textContent = String(m.chunks_loaded || 0);
    document.getElementById('kpi-entities').textContent = `${m.entities || 0} active entities`;
    const totalNet = (m.rx_kbps || 0) + (m.tx_kbps || 0);
    document.getElementById('kpi-net').textContent = `${totalNet.toFixed(1)} kb/s`;
    document.getElementById('kpi-net-sub').textContent = `RX ${(m.rx_kbps || 0).toFixed(1)} / TX ${(m.tx_kbps || 0).toFixed(1)} kb/s`;

    document.getElementById('tab-tps-val').textContent = (m.tps || 0).toFixed(1);
    document.getElementById('tab-cpu-val').textContent = `${(m.cpu_percent || 0).toFixed(1)}%`;
    document.getElementById('tab-ram-val').textContent = `${Math.round(m.memory_mb || 0)} MB`;
    document.getElementById('tab-ram-sub').textContent = `Host ${Math.round((m.host_memory_used_mb || 0) / 1024)}/${Math.round((m.host_memory_total_mb || 0) / 1024)} GB`;

    if (document.querySelector('#view-performance.active')) renderTiming(m);
    const rate = m.hz || state.config?.tick_rate || 20;
    byId('tab-tps-sub').textContent = rate + ' Hz';
    byId('tick-budget').textContent = (1000/rate).toFixed(1)+' ms available per tick';
    if (state.pausedMetrics) return;
    const hist = state.history.slice(-30);
    if (state.activeMetric === 'tps') {
      document.getElementById('m098-title').textContent = 'Server Tick Rate (TPS)';
      const target = rate;
      document.getElementById('m098-delta').textContent = m.tps >= target * .975 ? `On target · ${target} Hz` : (m.tps > 0 ? `Below ${target} Hz` : 'Idle');
      renderDigits((m.tps || 0).toFixed(1));
      renderSparkline(hist.map((x) => x.tps || 0), 0, target * 1.1);
    } else if (state.activeMetric === 'cpu') {
      document.getElementById('m098-title').textContent = 'Server CPU Usage';
      document.getElementById('m098-delta').textContent = `${(m.mspt || 0).toFixed(1)} ms/tick`;
      renderDigits(`${(m.cpu_percent || 0).toFixed(1)}%`);
      renderSparkline(hist.map((x) => x.cpu_percent || 0), 0, 100);
    } else {
      document.getElementById('m098-title').textContent = 'Process Memory (MB)';
      document.getElementById('m098-delta').textContent = `Host ${Math.round(m.host_memory_used_mb || 0)} MB`;
      renderDigits(`${Math.round(m.memory_mb || 0)} MB`);
      const peak = Math.max(256, ...hist.map((x) => x.memory_mb || 0)) * 1.2;
      renderSparkline(hist.map((x) => x.memory_mb || 0), 0, peak);
    }
  }

  document.querySelectorAll('.u098-tb').forEach((btn) => {
    btn.addEventListener('click', () => {
      state.activeMetric = btn.dataset.metric;
      document.querySelectorAll('.u098-tb').forEach((b) => b.setAttribute('aria-pressed', String(b === btn)));
      renderMetrics(state.history[state.history.length - 1]);
    });
  });

  document.getElementById('m098-pause').addEventListener('click', (e) => {
    state.pausedMetrics = !state.pausedMetrics;
    e.currentTarget.setAttribute('aria-pressed', String(state.pausedMetrics));
    document.getElementById('live-metric-card').classList.toggle('paused', state.pausedMetrics);
    e.currentTarget.innerHTML = state.pausedMetrics
      ? '<svg viewBox="0 0 14 14"><path d="M3.5 2.2v9.6L11.6 7z"/></svg>'
      : '<svg viewBox="0 0 14 14"><rect x="3" y="2.5" width="3" height="9" rx="1"/><rect x="8" y="2.5" width="3" height="9" rx="1"/></svg>';
  });

  let lastEvent = 0;
  function appendEvents(entries) {
    for (const entry of entries) {
      if (entry.id <= lastEvent) continue;
      lastEvent = entry.id;
      state.logs.push(entry);
    }
    if (state.logs.length > 500) state.logs.splice(0,state.logs.length-500);
  }
  function eventRow(entry) {
    const time = entry.timestamp ? new Date(entry.timestamp).toTimeString().slice(0,8) : entry.time;
    const text = entry.source === 'update' ? presentMessage(entry.message) : entry.message;
    return '<div class="log"><time>'+escapeHtml(time)+'</time><b class="'+escapeHtml(entry.level.toLowerCase())+'">'+escapeHtml(entry.level)+'</b><span>'+escapeHtml(text)+'</span></div>';
  }
  function renderLogs() {
    const q = state.searchQuery.trim().toLowerCase();
    const filtered = state.logs.filter((l) => {
      if (state.onlyErrors && l.level !== 'ERROR' && l.level !== 'WARN') return false;
      if (state.onlyChat && l.level !== 'CHAT') return false;
      if (q && !l.message.toLowerCase().includes(q) && !l.source.toLowerCase().includes(q) && !l.level.toLowerCase().includes(q)) return false;
      return true;
    });
    const vp = document.getElementById('console-viewport');
    const pinned = vp.scrollHeight - vp.clientHeight - vp.scrollTop < 35;
    const empty = '<div class="log-empty">' + (state.logs.length ? 'No matching events.' : 'No events in this session yet.') + '</div>';
    vp.innerHTML = filtered.map(eventRow).join('') || empty;
    if (pinned) vp.scrollTop = vp.scrollHeight;
    document.getElementById('console-status').textContent = filtered.length + ' of ' + state.logs.length + ' events';
    const mini = document.getElementById('mini-console');
    mini.innerHTML = state.logs.slice(-12).map(eventRow).join('') || '<div class="log-empty">No recent activity.</div>';
    mini.scrollTop = mini.scrollHeight;
  }

  function escapeHtml(str) {
    return String(str).replace(/[&<>"']/g, (m) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[m]));
  }

  document.getElementById('filter-errors').addEventListener('click', (e) => {
    state.onlyErrors = !state.onlyErrors;
    state.onlyChat = false;
    byId('filter-chat').setAttribute('aria-pressed','false');
    e.currentTarget.setAttribute('aria-pressed', String(state.onlyErrors));
    renderLogs();
  });
  document.getElementById('filter-chat').addEventListener('click', (e) => {
    state.onlyChat = !state.onlyChat;
    state.onlyErrors = false;
    byId('filter-errors').setAttribute('aria-pressed','false');
    e.currentTarget.setAttribute('aria-pressed', String(state.onlyChat));
    renderLogs();
  });
  document.getElementById('log-search').addEventListener('input', (e) => {
    state.searchQuery = e.target.value;
    renderLogs();
  });
  document.getElementById('btn-clear-logs').addEventListener('click', () => {
    state.logs = [];
    renderLogs();
  });

  function renderPlayers(players) {
    state.players = players || [];
    document.getElementById('nav-player-count').textContent = String(state.players.length);
    document.getElementById('kpi-players').textContent = `${state.players.length} / ${state.config?.max_players || 20}`;
    byId('active-players').replaceChildren(...state.players.map(player => new Option(player.name,player.name)));
    byId('diag-peers').innerHTML = state.players.map(player => '<div><b>'+escapeHtml(player.name)+'</b><strong>'+Number(player.ping_ms)+' ms</strong></div>').join('') || 'No players connected.';
    const tbody = document.getElementById('players-tbody');
    if (!state.players.length) {
      tbody.innerHTML = '<tr class="empty-row"><td colspan="5">No players connected.</td></tr>';
      return;
    }
    tbody.innerHTML = state.players
      .map((p) => `
        <tr>
          <td>#${p.id}</td>
          <td><strong>${escapeHtml(p.name)}</strong></td>
          <td>${p.ping_ms} ms</td>
          <td>${p.x.toFixed(1)}, ${p.y.toFixed(1)}, ${p.z.toFixed(1)}</td>
          <td>
            <div class="action-group">
              <button type="button" class="btn btn-ghost btn-sm" data-paction="op" data-pname="${escapeHtml(p.name)}">Op</button>
              <button type="button" class="btn btn-ghost btn-sm" data-paction="kick" data-pname="${escapeHtml(p.name)}">Kick</button>
              <button type="button" class="btn btn-danger btn-sm" data-paction="ban" data-pname="${escapeHtml(p.name)}">Ban</button>
            </div>
          </td>
        </tr>`)
      .join('');
    tbody.querySelectorAll('[data-paction]').forEach((b) => {
      b.addEventListener('click', async () => {
        try {
          await api('/api/players/action', 'POST', { player: b.dataset.pname, action: b.dataset.paction });
          showToast(`Sent ${b.dataset.paction} for ${b.dataset.pname}`);
        } catch (err) {
          showToast(err.message, true);
        }
      });
    });
  }

  function applyConfig(cfg, binaryExists, binaryPath) {
    state.config = cfg;
    document.getElementById('tab-tps-sub').textContent = `${cfg.tick_rate || 20} Hz`;
    cfg.game_host ||= gameDomain;
    cfg.panel_host ||= panelDomain;
    cfg.vps_ip ||= publicIp;
    const ep = gameDomain || (cfg.game_host ? cfg.game_host + ':' + cfg.port : '') || `${cfg.bind_address}:${cfg.port}`;
    document.getElementById('endpoint-label').textContent = gameDomain || `${ep} UDP`;
    document.getElementById('tb-endpoint').textContent = ep;
    renderConnections(cfg);
    byId('admission').textContent = (cfg.whitelist ? 'The whitelist is enabled.' : 'The whitelist is disabled.') + (cfg.password ? ' A password is required.' : ' Players can join without a password.') + ' Changes to admission settings take effect on restart.';
    byId('update-auto').textContent = cfg.auto_sync ? 'On' : 'Off';
    byId('app-auto').textContent = cfg.auto_update_app ? 'Automatic' : 'Manual';
    if (typeof binaryExists === 'boolean') setReady(binaryExists);
    const form = document.getElementById('settings-form');
    Object.keys(cfg).forEach((k) => {
      const el = form.elements.namedItem(k);
      if (el && el.type==='checkbox') el.checked=!!cfg[k];
      else if (el) el.value = cfg[k] ?? '';
    });
    gameModeSelect.setValue(cfg.game_mode || 'creative');
    swApp.set(cfg.auto_update_app !== false, false);
    swAutoSync.set(cfg.auto_sync !== false, false);
    swAutoRestart.set(Boolean(cfg.auto_restart), false);
    swJsonTelemetry.set(Boolean(cfg.json_telemetry_flag), false);
  }

  document.getElementById('btn-start').addEventListener('click', async () => {
    try { await api('/api/server/start', 'POST'); showToast('Starting server…'); }
    catch (e) { showToast(e.message, true); }
  });
  document.getElementById('btn-stop').addEventListener('click', async () => {
    try { await api('/api/server/stop', 'POST'); showToast('Server stopped'); }
    catch (e) { showToast(e.message, true); }
  });
  document.getElementById('btn-restart').addEventListener('click', async () => {
    try { await api('/api/server/restart', 'POST'); showToast('Restarting server…'); }
    catch (e) { showToast(e.message, true); }
  });

  document.getElementById('quick-chat-form').addEventListener('submit', async (e) => {
    e.preventDefault();
    const inp = document.getElementById('quick-chat-input');
    const text = inp.value.trim();
    if (!text) return;
    try {
      await api('/api/server/chat', 'POST', { message: text });
      inp.value = '';
    } catch (err) {
      showToast(err.message, true);
    }
  });

  const consoleInput = document.getElementById('console-input');
  document.getElementById('console-form').addEventListener('submit', async (e) => {
    e.preventDefault();
    const text = consoleInput.value.trim();
    if (!text) return;
    state.cmdHistory.unshift(text);
    state.cmdCursor = -1;
    const mode = consoleModeSelect.getValue();
    try {
      if (mode === 'chat') await api('/api/server/chat', 'POST', { message: text });
      else await api('/api/server/command', 'POST', { command: text });
      consoleInput.value = '';
    } catch (err) {
      showToast(err.message, true);
    }
  });
  consoleInput.addEventListener('keydown', (e) => {
    if (e.key === 'ArrowUp' && state.cmdHistory.length) {
      e.preventDefault();
      state.cmdCursor = Math.min(state.cmdHistory.length - 1, state.cmdCursor + 1);
      consoleInput.value = state.cmdHistory[state.cmdCursor];
    } else if (e.key === 'ArrowDown') {
      e.preventDefault();
      state.cmdCursor = Math.max(-1, state.cmdCursor - 1);
      consoleInput.value = state.cmdCursor >= 0 ? state.cmdHistory[state.cmdCursor] : '';
    }
  });
  document.querySelectorAll('.cmd-chip').forEach((c) => {
    c.addEventListener('click', async () => {
      try { await api('/api/server/command', 'POST', { command: c.dataset.cmd }); }
      catch (err) { showToast(err.message, true); }
    });
  });
  document.getElementById('btn-refresh-players').addEventListener('click', async () => {
    try { await api('/api/server/command', 'POST', { command: 'list' }); showToast('Requested player list'); }
    catch (err) { showToast(err.message, true); }
  });

  const byId = (id) => document.getElementById(id);
  function renderTiming(m) {
    const hz = Number(m.hz || 0);
    const budget = hz ? 1000/hz : 0;
    const points = state.history.slice(-90).filter(p => p.hz && p.uptime_secs <= m.uptime_secs);
    const fmt = value => hz ? Number(value || 0).toFixed(2)+' ms' : '—';
    byId('diag-rate').textContent = hz ? m.tps.toFixed(1)+' TPS' : '—';
    byId('diag-target').textContent = hz ? hz+' Hz target' : 'Waiting for telemetry';
    byId('diag-peak').textContent = fmt(m.peak_mspt);
    byId('diag-mean').textContent = hz ? fmt(m.mspt)+' average' : 'Processing time';
    byId('diag-late').textContent = fmt(m.late_ms);
    byId('diag-over').textContent = hz ? m.overruns : '—';
    byId('diag-budget').textContent = hz ? fmt(budget)+' per tick' : '';
    const peak = Math.max(0,...points.map(p=>p.peak_mspt));
    const max = Math.max(1,peak);
    byId('timing-plot').replaceChildren(...points.map(p => {
      const bar = document.createElement('i');
      bar.title = new Date(p.timestamp).toLocaleTimeString()+' · '+fmt(p.peak_mspt);
      bar.style.height = Math.max(2,100*p.peak_mspt/max)+'%';
      if (p.overruns) bar.className = 'over';
      return bar;
    }));
    byId('diag-note').textContent = hz ? 'Each bar shows the slowest tick in a sample. Amber marks a missed deadline. Peak in view was '+fmt(peak)+'.' : 'Start the server with telemetry enabled to see tick times.';
  }

  function renderConnections(cfg) {
    const ip = cfg.vps_ip || '';
    const game = cfg.game_host || '';
    const panel = cfg.panel_host || '';
    const ready = game && panel;
    const changed = managed && (game !== gameDomain || panel !== panelDomain || ip !== publicIp);
    const local = ['0.0.0.0','::'].includes(cfg.bind_address) ? '127.0.0.1' : cfg.bind_address;
    const direct = (game ? 'udp://'+game : local)+':'+cfg.port;
    byId('game-address').textContent = gameDomain || direct;
    byId('panel-address').textContent = panelDomain ? 'https://'+panelDomain : location.origin;
    byId('network-route').textContent = managed ? 'Players use the game domain over HTTPS port 443. Keep the panel URL and access token private.' : 'This launcher uses direct UDP. For remote players, set up DNS and forward the game port. A loopback address works only on this computer.';
    byId('domain-status').textContent = !ready ? 'Setup required' : changed ? 'Pending changes' : managed ? 'Configured' : 'DNS guide';
    byId('dns-records').replaceChildren(...[game,panel].filter(Boolean).map(host => {
      const row = document.createElement('div');
      const kind = document.createElement('span');
      const name = document.createElement('code');
      kind.textContent = ip.includes(':') ? 'AAAA' : ip ? 'A' : 'A / AAAA';
      name.textContent = host+'  →  '+(ip || 'your VPS address');
      row.append(kind,name);
      return row;
    }));
    byId('dns-help').textContent = ready ? 'Create these records at your DNS provider. Saving addresses here does not change DNS.' : 'Enter a game domain and a separate panel domain in Settings to see the records.';
    const safe = ready && [game,panel].every(name=>/^[a-z0-9][a-z0-9.-]+[a-z]$/.test(name)) && /^[a-fA-F0-9:.]*$/.test(ip);
    byId('apply-box').hidden = !safe || !changed;
    byId('apply-command').textContent = safe && changed ? 'sudo systemctl stop ashenwilds\nsudo bash /usr/local/sbin/ashenwilds-config '+[game,panel,ip].filter(Boolean).join(' ') : '';
  }

  document.querySelectorAll('[data-copy]').forEach(button => button.onclick = async () => {
    const field = byId(button.dataset.copy);
    try {
      await navigator.clipboard.writeText(field.textContent);
      showToast('Copied');
    } catch {
      const range = document.createRange();
      range.selectNodeContents(field);
      const selection = window.getSelection();
      selection.removeAllRanges();
      selection.addRange(range);
      showToast('Press Ctrl+C to copy');
    }
  });
  const review = byId('access-review');
  async function accessCommand(command) {
    try {
      await api('/api/server/command','POST',{command});
      selectView('console');
      state.onlyErrors = state.onlyChat = false;
      state.searchQuery = byId('log-search').value = '';
      for (const id of ['filter-chat','filter-errors']) byId(id).setAttribute('aria-pressed','false');
      renderLogs();
      const pane = byId('console-viewport');
      pane.scrollTop = pane.scrollHeight;
    } catch (error) { showToast(error.message,true); }
  }
  byId('list-access').onclick = () => accessCommand('whitelist list');
  byId('access-form').onsubmit = e => {
    e.preventDefault();
    const action = byId('access-action');
    const player = byId('access-player').value.trim();
    if (!player || /["\\\r\n]/.test(player)) return showToast('Enter a valid player name.',true);
    byId('access-summary').textContent = action.selectedOptions[0].textContent+' · '+player;
    byId('access-confirm').onclick = () => {
      review.close();
      accessCommand(action.value+' "'+player+'"');
    };
    review.showModal();
  };
  byId('access-cancel').onclick = () => review.close();

  const drop = byId('file-drop');
  const pick = drop.querySelector('input');
  const zone = drop.querySelector('button');
  const transfers = drop.querySelector('ul');
  const fileModal = byId('file-action');
  let folder = 'worlds';
  let toDelete = null;
  let requestId = 0;
  let transferring = false;
  const fileUrl = (action, path) => '/api/files' + action + '?path=' + encodeURIComponent(path);
  function fileSize(n) {
    return n < 1024 ? n + ' B' : n < 1048576 ? (n/1024).toFixed(1) + ' KiB' : (n/1048576).toFixed(1) + ' MiB';
  }
  function fileAccess() {
    const live = ['starting', 'running', 'stopping'].includes(state.status);
    const locked = state.syncing || (live && folder.split('/')[0] !== 'backups');
    const busy = transferring || state.syncing;
    byId('file-help').textContent = state.syncing ? 'File changes will be available after sync.' :
      locked ? 'Stop the server to change files here. You can still upload to Backups.' :
      folder.startsWith('backups') ? 'Keep a separate copy here, even while the server is running.' :
      folder.startsWith('worlds') ? 'Upload a .world file, then choose its path in Settings.' : 'Files are stored as uploaded. Archives stay compressed.';
    zone.disabled = locked || busy;
    byId('new-folder').disabled = locked || busy;
    document.querySelectorAll('[data-remove]').forEach(el => el.disabled = locked || busy);
    document.querySelectorAll('[data-download]').forEach(el => el.disabled = state.syncing || (live && folder.startsWith('worlds')));
    document.querySelectorAll('[data-area], #crumbs button, [data-folder], #file-reload').forEach(el => el.disabled = busy);
  }
  function fileButton(label, onClick, kind = 'btn btn-sm btn-ghost') {
    const button = document.createElement('button');
    button.type = 'button';
    button.className = kind;
    button.textContent = label;
    button.onclick = onClick;
    return button;
  }
  async function download(path, name) {
    try {
      const res = await fetch(fileUrl('/download',path), {headers: authHeaders()});
      if (!res.ok) throw new Error(await res.text());
      const url = URL.createObjectURL(await res.blob());
      const a = document.createElement('a');
      a.href = url;
      a.download = name;
      a.click();
      setTimeout(() => URL.revokeObjectURL(url), 60000);
    } catch (e) { showToast(e.message,true); }
  }
  function askFile(name) {
    toDelete = name;
    byId('file-question').textContent = name ? 'Delete this item?' : 'New folder';
    byId('file-target').textContent = name ? folder + '/' + name + ' will be permanently deleted.' : 'Create in ' + folder;
    byId('folder-label').hidden = !!name;
    byId('folder-name').disabled = !!name;
    byId('folder-name').value = '';
    byId('file-confirm').textContent = name ? 'Delete' : 'Create folder';
    byId('file-confirm').className = name ? 'btn btn-danger' : 'btn btn-primary';
    fileModal.showModal();
    byId(name ? 'file-cancel' : 'folder-name').focus();
  }
  byId('file-cancel').onclick = () => fileModal.close();
  byId('new-folder').onclick = () => askFile(null);
  byId('file-action-form').onsubmit = async (e) => {
    e.preventDefault();
    const name = toDelete || byId('folder-name').value.trim();
    if (!name || /[\\/]/.test(name)) return showToast('Choose a folder name without slashes.',true);
    try {
      byId('file-confirm').disabled = true;
      await api(fileUrl(toDelete ? '/delete' : '/folder',folder + '/' + name),'POST');
      fileModal.close();
      showToast(toDelete ? 'Deleted ' + name : 'Created ' + name);
      await showFolder();
    } catch (err) {
      fileModal.close();
      showToast(err.message,true);
    } finally { byId('file-confirm').disabled = false; }
  };
  async function showFolder(path = folder) {
    const id = ++requestId;
    if (path !== folder) transfers.replaceChildren();
    folder = path;
    const list = byId('file-list');
    list.textContent = 'Loading files…';
    const parts = path.split('/');
    document.querySelectorAll('[data-area]').forEach(el => el.setAttribute('aria-pressed',String(el.dataset.area === parts[0])));
    const crumbs = byId('crumbs');
    crumbs.replaceChildren();
    parts.forEach((part,i) => {
      if (i) crumbs.append(' / ');
      crumbs.append(fileButton(part,() => showFolder(parts.slice(0,i+1).join('/')),'link-btn'));
    });
    fileAccess();
    try {
      const {items} = await api(fileUrl('',path));
      if (id !== requestId) return;
      items.sort((a,b) => Number(b.folder) - Number(a.folder) || a.name.localeCompare(b.name));
      list.textContent = items.length ? '' : 'This folder is empty.';
      for (const item of items) {
        const row = document.createElement('div');
        row.className = 'file-row';
        const full = path + '/' + item.name;
        const title = document.createElement('div');
        title.className = 'file-name';
        const icon = document.createElement('span');
        icon.className = item.folder ? 'folder-icon' : 'document-icon';
        icon.setAttribute('aria-hidden','true');
        title.append(icon);
        const actions = document.createElement('div');
        actions.className = 'file-actions';
        if (item.folder) {
          const open = fileButton(item.name,() => showFolder(full),'link-btn');
          open.dataset.folder = '';
          title.append(open);
        } else {
          title.append(item.name);
          const get = fileButton('Download',() => download(full,item.name));
          get.dataset.download = '';
          actions.append(get);
        }
        const remove = fileButton('Delete',() => askFile(item.name),'btn btn-danger btn-sm');
        remove.dataset.remove = '';
        actions.append(remove);
        const date = document.createElement('time');
        date.textContent = item.modified ? new Date(item.modified*1000).toLocaleString(undefined,{dateStyle:'medium', timeStyle:'short'}) : '—';
        const size = document.createElement('span');
        size.textContent = item.folder ? 'Folder' : fileSize(item.size);
        row.append(title,date,size,actions);
        list.append(row);
      }
      fileAccess();
    } catch(e) { if (id === requestId) list.textContent = e.message; }
  }
  byId('file-reload').onclick = () => showFolder();
  document.querySelectorAll('[data-area]').forEach(el => el.onclick = () => showFolder(el.dataset.area));
  function upload(file, path, row, label) {
    return new Promise((resolve,reject) => {
      if (file.size > 67108864) return reject(new Error('Over 64 MiB'));
      const xhr = new XMLHttpRequest();
      xhr.open('POST',fileUrl('/upload',path + '/' + file.name));
      if (panelToken) xhr.setRequestHeader('Authorization','Bearer '+panelToken);
      xhr.upload.onprogress = e => {
        if (!e.lengthComputable) return;
        row.style.setProperty('--p',e.loaded/Math.max(1,e.total));
        label.textContent = fileSize(e.loaded) + ' / ' + fileSize(file.size);
      };
      xhr.onload = () => xhr.status === 200 ? resolve() : reject(new Error(xhr.responseText.slice(0,120) || 'Upload failed'));
      xhr.onabort = xhr.onerror = xhr.ontimeout = () => reject(new Error('Upload interrupted'));
      xhr.timeout = 240000;
      xhr.send(file);
    });
  }
  async function addFiles(files) {
    if (!files.length || zone.disabled) return;
    const path = folder;
    transferring = true;
    fileAccess();
    transfers.replaceChildren();
    try {
      for (const file of files) {
        const row = document.createElement('li');
        row.className = 'u032-row';
        row.innerHTML = '<span class="u032-ic" style="--c:var(--ux-accent)" aria-hidden="true"></span><span class="u032-meta"><b></b><small></small></span><span class="u032-st"><span class="u032-spin"></span></span><span class="u032-bar" aria-hidden="true"></span>';
        row.querySelector('.u032-ic').textContent = file.name.split('.').pop().slice(0,4).toUpperCase();
        row.querySelector('b').textContent = file.name;
        const label = row.querySelector('small');
        const status = row.querySelector('.u032-st');
        label.textContent = 'Uploading…';
        transfers.append(row);
        try {
          await upload(file,path,row,label);
          label.textContent = fileSize(file.size) + ' · Uploaded';
          status.innerHTML = '<svg viewBox="0 0 16 16" aria-hidden="true"><path d="M3.5 8.4l3 3 6-6.4"/></svg>';
          row.classList.add('done');
          setTimeout(() => row.remove(),5500);
        } catch (err) {
          row.classList.add('fail');
          label.textContent = err.message;
          status.textContent = '!';
        }
      }
    } finally {
      transferring = false;
      fileAccess();
      await showFolder();
    }
  }
  zone.onclick = () => pick.click();
  pick.onchange = () => { addFiles(Array.from(pick.files)); pick.value = ''; };
  let depth = 0;
  for (const evt of ['dragover','drop']) window.addEventListener(evt,e => e.preventDefault());
  zone.ondragenter = e => { e.preventDefault(); if (!zone.disabled && ++depth === 1) drop.classList.add('is-over'); };
  zone.ondragleave = () => { if (--depth <= 0) { depth = 0; drop.classList.remove('is-over'); } };
  zone.ondrop = e => {
    e.preventDefault();
    depth = 0;
    drop.classList.remove('is-over');
    addFiles(Array.from(e.dataTransfer.files));
  };

  const syncBtn = byId('btn-sync');
  const syncWidget = byId('sync-widget');
  let checking = false;
  const animateSync = (() => {
    const root = syncWidget;
    const tWrap = root.querySelector('.u080-t');
    const sub = root.querySelector('.u080-sub');
    const rm = window.matchMedia('(prefers-reduced-motion: reduce)');
    let moving = false;
    let orbitFrame;
    var sys = root.querySelector('.u080-sys'), core = root.querySelector('.u080-core');
    var O = [[105, -18, 5.5, '#22C3A6', 12], [75, 24, 3.6, '#FF6B8B', 10], [50, -58, 2.2, '#FFB547', 9]];
    var planets = [];
    O.forEach(function (o, i) {
      [0, Math.PI].forEach(function (ph, k) {
        var p = document.createElement('i');
        p.className = 'u080-p';
        p.style.setProperty('--c', o[3]); p.style.setProperty('--s', (k ? o[4] - 4 : o[4]) + 'px');
        if (k) p.style.opacity = '.7';
        sys.insertBefore(p, core);
        planets.push({ el: p, o: o, ph: ph + i });
      });
    });
    var orbitT = 0, lastF = performance.now();
    function orbit(now) {
      if (!root.isConnected) return;
      if (moving && !rm.matches) orbitT += (now - lastF) / 1000;
      lastF = now;
      planets.forEach(function (p) {
        var o = p.o, a = p.ph + orbitT * Math.PI * 2 / o[2], tl = o[1] * Math.PI / 180;
        var x = Math.cos(a) * o[0], y = Math.sin(a) * o[0] * 0.38;
        var rx = x * Math.cos(tl) - y * Math.sin(tl), ry = x * Math.sin(tl) + y * Math.cos(tl);
        p.el.style.transform = 'translate(' + (115 + rx).toFixed(1) + 'px,' + (100 + ry).toFixed(1) + 'px)';
        p.el.style.zIndex = Math.sin(a) < 0 ? 0 : 2;
      });
      if (moving && !rm.matches) orbitFrame = requestAnimationFrame(orbit);
    }
    function title(txt) {
      var old = tWrap.querySelector('b:not(.out)'), b = document.createElement('b');
      b.textContent = txt; b.className = 'in';
      tWrap.appendChild(b); void b.offsetWidth; b.className = '';
      if (old) { old.className = 'out'; setTimeout(function () { old.remove(); }, 450); }
    }
    orbit(performance.now());
    return function(heading,detail,mode) {
      root.classList.toggle('is-done',mode === 'done');
      root.classList.toggle('is-paused',mode !== 'run');
      moving = mode === 'run';
      cancelAnimationFrame(orbitFrame);
      lastF = performance.now();
      if (moving && !rm.matches) orbitFrame = requestAnimationFrame(orbit);
      if (tWrap.querySelector('b:not(.out)')?.textContent !== heading) title(heading);
      sub.textContent = detail;
    };
  })();
  function presentMessage(value) {
    return String(value).replace(/https?:\/\/[^\s)]*github[^\s)]*/gi,'the update service').replace(/github/gi,'update service');
  }
  function updateSyncProgress(p) {
    state.syncing = !p.done;
    const message = presentMessage(p.message);
    const headings = {checking:'Checking files', downloading:'Downloading', installing:'Installing', done:'Sync complete',error:'Sync failed'};
    const title = headings[p.stage] || 'Updating files';
    animateSync(title,p.done ? (p.error ? 'Check the connection and try again' : 'Files verified') : Math.round(p.percent) + '%',p.done ? (p.error ? 'error' : 'done') : 'run');
    byId('sync-live').textContent = message;
    syncBtn.textContent = p.done ? (p.error ? 'Try again' : 'Sync again') : 'Syncing…';
    if (p.done && !p.error) setReady(true);
    renderStatus(state.status);
    if (p.done && !document.querySelector('#view-updates.active')) showToast(message,!!p.error);
  }
  function setReady(ready) {
    byId('binary-chip').textContent = ready ? 'Server installed' : 'Setup required';
    byId('update-ready').textContent = ready ? 'Installed' : 'Missing';
  }
  syncBtn.onclick = async () => {
    updateSyncProgress({stage:'checking',percent:0,message:'Checking server files…'});
    try {
      await api('/api/updates/sync','POST');
      if (state.syncing) updateSyncProgress({done:true,stage:'done',message:'Server files verified.'});
    } catch(err) {
      if (state.syncing) updateSyncProgress({done:true,stage:'error',error:true,message:err.message});
    }
  };
  byId('btn-check').onclick = async () => {
    checking = true;
    renderStatus(state.status);
    animateSync('Checking files','Reading server files…','run');
    byId('sync-live').textContent = 'Checking server files…';
    try {
      const info = await api('/api/updates/check');
      setReady(info.binary_present);
      const message = info.pending ? info.pending+' of '+info.file_count+' files to download · '+fileSize(info.download_bytes) : 'All '+info.file_count+' files verified.';
      if (!state.syncing) {
        byId('sync-live').textContent = message;
        animateSync(info.pending ? 'Updates available' : 'Up to date',info.pending ? fileSize(info.download_bytes) : 'All files verified',info.pending ? 'idle' : 'done');
      }
    } catch(err) {
      if (!state.syncing) {
        byId('sync-live').textContent = presentMessage(err.message);
        animateSync('Check failed','Try again in a moment','error');
      }
    } finally { checking = false; renderStatus(state.status); }
  };

  document.getElementById('settings-form').addEventListener('submit', async (e) => {
    e.preventDefault();
    const form = e.currentTarget;
    const next = Object.assign({}, state.config || {}, {
      server_name: form.server_name.value.trim(),
      bind_address: form.bind_address.value.trim() || '0.0.0.0',
      port: Number(form.port.value) || 27186,
      world_file: form.world_file.value.trim() || 'worlds/server.world',
      world_name: form.world_name.value.trim() || 'Ashen Wilds World',
      world_seed: form.world_seed.value.trim(),
      max_players: Number(form.max_players.value) || 20,
      game_host: form.game_host.value.trim().toLowerCase(),
      panel_host: form.panel_host.value.trim().toLowerCase(),
      vps_ip: form.vps_ip.value.trim(),
      view_distance: Number(form.view_distance.value),
      autosave: Number(form.autosave.value),
      tick_rate: Number(form.tick_rate.value),
      whitelist: form.whitelist.checked,
      password: form.password.value,
      game_mode: gameModeSelect.getValue(),
      install_dir: form.install_dir.value.trim() || 'server-runtime',
      custom_binary: form.custom_binary.value.trim(),
      extra_args: form.extra_args.value.trim(),
      auto_sync: swAutoSync.get(),
      auto_update_app: swApp.get(),
      auto_restart: swAutoRestart.get(),
      json_telemetry_flag: swJsonTelemetry.get(),
    });
    try {
      await api('/api/config', 'POST', next);
      showToast('Settings saved');
      refreshInitialState();
    } catch (err) {
      showToast(err.message, true);
    }
  });

  async function refreshInitialState() {
    try {
      const data = await api('/api/state');
      if (panelToken) sessionStorage.setItem('aw_panel_token', panelToken);
      if (login.open) login.close();
      logout.hidden = !panelToken || hasNativeIpc;
      gameDomain = data.game_domain || '';
      panelDomain = data.panel_domain || '';
      publicIp = data.public_ip || '';
      managed = !!data.managed;
      if (managed) {
        const inputs = document.getElementById('settings-form').elements;
        for (const field of ['custom_binary', 'install_dir', 'extra_args', 'bind_address']) inputs[field].disabled = true;
      }
      if (!connected) connectWs();
      document.getElementById('platform-badge').textContent =
        data.platform === 'windows' ? 'Server Launcher' : 'Web Panel';
      applyConfig(data.config, data.binary_exists, data.binary_path);
      if (data.syncing && !state.syncing) updateSyncProgress({stage:'checking',percent:0,message:'Sync in progress…'});
      if (!data.syncing && state.syncing) {
        animateSync('Server files','Check for missing or changed files','idle');
        syncBtn.textContent = 'Sync now';
        byId('sync-live').textContent = '';
      }
      state.syncing = data.syncing;
      renderStatus(data.status);
      appendEvents(data.logs || []);
      state.history = data.history || [];
      renderLogs();
      renderPlayers(data.players);
      renderMetrics(data.metrics);
    } catch (err) {
      if (!login.open) showToast('Connection failed: ' + err.message, true);
    }
  }

  function connectWs() {
    const proto = location.protocol === 'https:' ? 'wss:' : 'ws:';
    connected = true;
    const ws = new WebSocket(`${proto}//${location.host}/ws`);
    const ind = document.getElementById('ws-indicator');
    const lbl = document.getElementById('ws-label');
    ws.onopen = () => {
      if (panelToken) ws.send(panelToken);
      ind.classList.add('online');
      lbl.textContent = 'Connected';
    };
    ws.onclose = () => {
      ind.classList.remove('online');
      lbl.textContent = 'Reconnecting...';
      connected = false;
      setTimeout(() => { if (!login.open && !connected) refreshInitialState(); }, 2000);
    };
    ws.onmessage = (ev) => {
      try {
        const msg = JSON.parse(ev.data);
        if (msg.type === 'status') renderStatus(msg.data);
        else if (msg.type === 'log') {
          appendEvents([msg.data]);
          renderLogs();
        } else if (msg.type === 'metrics') {
          if (!msg.data.uptime_secs || msg.data.uptime_secs < state.history.at(-1)?.uptime_secs) state.history = [];
          state.history.push(msg.data);
          if (state.history.length > 90) state.history.shift();
          renderMetrics(msg.data);
        } else if (msg.type === 'players') {
          renderPlayers(msg.data);
        } else if (msg.type === 'sync_progress') {
          updateSyncProgress(msg.data);
        } else if (msg.type === 'config_updated') {
          applyConfig(msg.data);
        }
      } catch (_) {}
    };
  }

  refreshInitialState();
})();
