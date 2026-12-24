<script lang="ts">
  import { tick, untrack } from "svelte";
  import { listen } from "@tauri-apps/api/event";
  import Sidebar from "./lib/components/Sidebar.svelte";
  import PlayerBar from "./lib/components/PlayerBar.svelte";
  import QueueRail from "./lib/components/QueueRail.svelte";
  import { fade } from "svelte/transition";
  import {
    commitOpenGlide,
    GLIDE_MS,
    holdPage,
    prepareOpenGlide,
    queueCard as queueCardTransition,
    queueDock,
    queueFloat,
    releasePageHold,
    startPendingGlide,
  } from "./lib/queueTransition";
  import Backdrop from "./lib/components/Backdrop.svelte";
  import { homeSearch } from "./lib/homeSearch.svelte";
  import Login from "./views/Login.svelte";
  import Onboarding from "./views/Onboarding.svelte";
  import TidalSignInPanel from "./lib/components/TidalSignInPanel.svelte";
  import NoticeArea from "./lib/components/NoticeArea.svelte";
  import Mini from "./views/Mini.svelte";
  import RoutedPage from "./lib/RoutedPage.svelte";
  import RackShell from "./lib/rack/RackShell.svelte";
  import RackMini from "./lib/rack/RackMini.svelte";
  import { createLamp } from "./lib/rack/lamp.svelte";
  import PlaylistPicker from "./lib/components/PlaylistPicker.svelte";
  import TrackInfoHost from "./lib/components/TrackInfoHost.svelte";
  import CollectionDialogs from "./lib/components/CollectionDialogs.svelte";
  import Wallpaper from "./lib/components/Wallpaper.svelte";
  import ToastHost from "./lib/components/ToastHost.svelte";
  import TrackAnnouncer from "./lib/components/TrackAnnouncer.svelte";
  import DragGhost from "./lib/components/DragGhost.svelte";
  import GlassFilters from "./lib/components/GlassFilters.svelte";
  import { dragDrop } from "./lib/dragDrop.svelte";
  import ContextMenu from "./lib/components/ContextMenu.svelte";
  import { dialogs } from "./lib/dialogs.svelte";
  import Neko from "./lib/components/Neko.svelte";
  import PerfHud from "./lib/components/PerfHud.svelte";
  import WindowControls from "./lib/components/WindowControls.svelte";
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import { isDragTarget } from "./lib/titlebar";
  import { createNav, type Route } from "./lib/nav.svelte";
  import { settingsJump } from "./lib/settingsJump.svelte";
  import {
    appearance,
    clampQueueWidth,
    QUEUE_WIDTH_MAX,
    QUEUE_WIDTH_MIN,
    ZOOM_DEFAULT,
    ZOOM_STEP,
    type UiMode,
  } from "./lib/appearance.svelte";
  import { routeTitle } from "./lib/titles";
  import { t } from "./lib/i18n.svelte";
  import { perf } from "./lib/perf.svelte";
  import { fieldLog, isMarkProblemShortcut } from "./lib/fieldLog.svelte";
  import MarkProblemDialog from "./lib/components/MarkProblemDialog.svelte";
  import { dismissBootScreen } from "./lib/bootScreen";
  import { perfHooks } from "./lib/perfHooks";
  import { makeSyntheticTracks, mixQueues } from "./lib/perfFixture";
  import { errorMessage } from "./lib/errors";
  import { showConfigProblem } from "./lib/configProblem";
  import { menu } from "./lib/menu.svelte";
  import {
    escapeTarget, isShortcutHandled, matchShortcut, matchZoomShortcut, type ShortcutAction,
    type ZoomAction,
  } from "./lib/shortcuts";
  import {
    atQueueEdge,
    createHoverIntent,
    QUEUE_PEEK_CLOSE_MS,
    QUEUE_PEEK_EDGE_PX,
    QUEUE_PEEK_OPEN_MS,
    QUEUE_PEEK_SLIDE_MS,
  } from "./lib/hoverIntent.svelte";
  import { createToasts } from "./lib/toasts.svelte";
  import { createMini } from "./lib/mini.svelte";
  import { createPlayer } from "./lib/player.svelte";
  import { createSleepTimer } from "./lib/sleepTimer.svelte";
  import { createAuthGate } from "./lib/authGate";
  import { createSourceGate, startSourceGate } from "./lib/sourceGate.svelte";
  import { deletedPlaylists } from "./lib/deletedPlaylists.svelte";
  import { oxitidePlaylists } from "./lib/oxitidePlaylists.svelte";
  import { tagHealth } from "./lib/tagHealth.svelte";
  import { sources } from "./lib/sources.svelte";
  import { scopeOptions, searchScope } from "./lib/searchScope.svelte";
  import { shortcutKeys } from "./lib/shortcutKeys.svelte";
  import { qualityDisplay as qualityPref, tidalFormats } from "./lib/tidalFormats.svelte";
  import { systemClock } from "./lib/clock.svelte";
  import { isTidalPage, leavesMini, startRouteFor } from "./lib/sourceGate";
  import { createDynamicColor } from "./lib/dynamicColor.svelte";
  import { createTintLayer } from "./lib/tintLayer.svelte";
  import { createFavorites } from "./lib/favorites.svelte";
  import { later } from "./lib/later.svelte";
  import { cast } from "./lib/cast.svelte";
  import { castTier } from "./lib/castTier.svelte";
  import { castStart } from "./lib/castStart.svelte";
  import CastQuitDialog from "./lib/components/CastQuitDialog.svelte";
  import CastReattachBanner from "./lib/components/CastReattachBanner.svelte";
  import { collaboratorsDialog } from "./lib/collaborators.svelte";
  import CollaboratorsDialog from "./lib/components/CollaboratorsDialog.svelte";
  import TagEditor from "./lib/components/TagEditor.svelte";
  import { createPlaylistActions } from "./lib/playlists.svelte";
  import { createM3u8Transfer, setM3u8Transfer } from "./lib/m3u8Transfer.svelte";
  import M3u8Report from "./lib/components/M3u8Report.svelte";
  import { createCollectionTree } from "./lib/collection.svelte";
  import { createCollectionActions } from "./lib/collectionActions.svelte";
  import { clearPagerCache } from "./lib/pager.svelte";
  import { clearViewCache } from "./lib/viewCache";
  import { clearPlaylistCovers } from "./lib/playlistArt.svelte";
  import { legacyPlaylistSource, parseSavedPlayFrom, playSource, type SavedPlayFrom } from "./lib/playSource.svelte";
  import { refSource, tidalDtoRef, type AlbumRef, type TrackRef } from "./lib/refs";
  import { rowToQueueItem } from "./lib/rows";
  import { scrobbled } from "./lib/scrobbled.svelte";
  import { trackFlags } from "./lib/trackFlags.svelte";
  import { api, FAVORITE_CHANGED_EVENT, FIELD_MARK_REQUESTED_EVENT, SCROBBLE_AUTH_ERROR_EVENT, SCROBBLE_SCROBBLED_EVENT, DESKTOP_COLORS_EVENT, type DesktopColors, SYSTEM_ACCENT_EVENT, WINDOW_MATERIAL_EVENT, trackToQueueItem, type AppGate, type FavoriteChange, type QueueItem, type RepeatMode, type SessionExpired, type StreamMeta, type WindowMaterial } from "./lib/api";
  import type { QualityDisplay } from "./lib/quality";
  import { updates } from "./lib/updates.svelte";
  import { SLEEP_FADE_MS } from "./lib/sleepTimer.svelte";
  import UpdateBadge from "./lib/components/UpdateBadge.svelte";
  import UpdateSheet from "./lib/components/UpdateSheet.svelte";
  import Welcome from "./lib/welcome/Welcome.svelte";
  import { WELCOME_MAJOR, type FeatureId } from "./lib/welcome/features";
  import { LIBRARY_PAGE } from "./lib/libraryPager.svelte";
  import { LOCAL_SOURCE, openLocalSetup } from "./lib/localLibrary";
  import { arrangeRequest, outputMenuRequest } from "./lib/shellRequests.svelte";

  interface ExpiredSession {
    queue: QueueItem[];
    index: number;
    position: number;
    shuffle: boolean;
    repeat: RepeatMode;
    playSource: SavedPlayFrom | null;
    stream: StreamMeta | null;
  }

  const nav = createNav(window.localStorage);
  /// Name links in the shell chrome (queue rail) leave Now Playing so the page
  /// they open is visible.
  function goFromChrome(route: Route) {
    nav.closeNowPlaying();
    nav.goto(route);
  }
  const toasts = createToasts();
  const player = createPlayer(toasts);
  const sleepTimer = createSleepTimer((fadeMs) => {
    api.fadeAndPause(fadeMs).catch((e) => toasts.show(errorMessage(e), { severity: "error" }));
  });
  createDynamicColor(player);
  createTintLayer(player);
  createLamp(player);
  const mini = createMini(toasts);
  // What the window shows (the start gate, onboarding, the login, the app) and what TIDAL's
  // state means to it. `appShown` keys the app's own behaviour; `gate.tidalLive` keys TIDAL's.
  const gate = createSourceGate();
  const appShown = $derived(gate.view === "app");
  // Read through `$derived`, so effects re-run when the answer changes, not on every
  // change to the source list.
  const tidalEnabled = $derived(gate.tidalEnabled);
  const tidalLive = $derived(gate.tidalLive);
  const inlineSignIn = $derived(appShown && !gate.tidalSignedIn && tidalEnabled && isTidalPage(nav.route));
  const favorites = createFavorites(toasts);
  // TIDAL Connect: failed casts and the cast's notices are toasts.
  cast.connect({ toasts });
  $effect(() => {
    cast.setSignedIn(gate.tidalSignedIn);
  });
  // The quality line's tier follows the cast's track.
  $effect(() => {
    castTier.observe(player.state);
  });
  // The waiting line tells a device starting a track from one buffering in it.
  $effect(() => {
    castStart.observe(player.state);
  });
  later.connect({ toasts, open: () => nav.goto({ name: "later" }) });
  const playlistActions = createPlaylistActions(toasts);
  // M3U8 import and export (V2-D22): the sidebar, the playlist page and the report dialog share it.
  setM3u8Transfer(createM3u8Transfer({ toasts, open: (id) => nav.goto({ name: "playlist", id }) }));
  const collection = createCollectionTree(toasts);
  const collectionActions = createCollectionActions(collection, toasts);

  // A created playlist or an add refreshes the tree (its counts), whichever
  // shell (sidebar or Rack) is showing it.
  let playlistRevisionSeen = untrack(() => playlistActions.revision);
  $effect(() => {
    const revision = playlistActions.revision;
    if (revision === playlistRevisionSeen) return;
    playlistRevisionSeen = revision;
    untrack(() => void collection.refresh());
  });

  // A drag never outlives the page it started on, or the session.
  $effect(() => {
    void nav.route;
    void gate.view;
    untrack(() => dragDrop.cancel());
  });

  // Custom window chrome (Windows): Rust decides; `data-chrome` turns on the
  // caption band (--titlebar-h) for every shell.
  let customChrome = $state(false);
  api
    .getCustomTitlebar()
    .then((custom) => {
      customChrome = custom;
      if (custom) document.documentElement.dataset.chrome = "custom";
    })
    .catch(() => {});

  let qualityDisplay = $state<QualityDisplay>("compact");
  let booting = $state(true);
  let error = $state("");
  let authError = $state("");
  let playerReady = $state(false);
  let expired = $state<ExpiredSession | null>(null);
  let sidebarRail = $state(false);
  let railTouched = $state(false);
  let queueOverlay = $state(false);

  $effect(() => {
    const media = window.matchMedia("(max-width: 760px)");
    const sync = () => (queueOverlay = media.matches);
    sync();
    media.addEventListener("change", sync);
    return () => media.removeEventListener("change", sync);
  });

  // Floating player bar / queue card (ui.player_bar_style / queue_style). A
  // narrow window keeps the docked bar and the modal queue overlay: there is
  // no room to inset either.
  const barFloats = $derived(appearance.playerBarStyle === "floating" && !queueOverlay);
  const queueCard = $derived(appearance.queueStyle === "floating" && !queueOverlay);

  function startQueueDrag(event: PointerEvent) {
    event.preventDefault();
    const startX = event.clientX;
    const startWidth = appearance.queueWidth;
    const target = event.currentTarget as HTMLElement;
    target.setPointerCapture(event.pointerId);
    let width = startWidth;
    const onMove = (e: PointerEvent) => {
      // The handle sits on the rail's left edge: dragging left widens.
      // Preview live without touching the config (writes happen once, on release).
      width = clampQueueWidth(startWidth + (startX - e.clientX));
      document.documentElement.style.setProperty("--queue-width", `${width}px`);
    };
    const onUp = () => {
      target.removeEventListener("pointermove", onMove);
      target.removeEventListener("pointerup", onUp);
      appearance.setQueueWidth(width).catch(() => {});
    };
    target.addEventListener("pointermove", onMove);
    target.addEventListener("pointerup", onUp);
  }

  /// Keyboard resize for the queue splitter (a slider over the rail width).
  /// Left/Right follow the handle, which sits on the rail's left edge, so
  /// ArrowLeft widens; Up/Down follow the value. Shift takes bigger steps.
  function onQueueResizeKeydown(event: KeyboardEvent) {
    const step = event.shiftKey ? 48 : 16;
    let width: number | null = null;
    if (event.key === "ArrowLeft" || event.key === "ArrowUp") width = appearance.queueWidth + step;
    else if (event.key === "ArrowRight" || event.key === "ArrowDown") width = appearance.queueWidth - step;
    else if (event.key === "Home") width = QUEUE_WIDTH_MIN;
    else if (event.key === "End") width = QUEUE_WIDTH_MAX;
    if (width === null) return;
    event.preventDefault();
    void appearance.setQueueWidth(width).catch(() => {});
  }

  $effect(() => {
    document.title = routeTitle(nav.route, nav.nowPlayingOpen);
  });

  // Restore focus to whatever opened Now Playing / the floating queue overlay
  // once it closes (both swap content out from under the focused element).
  let restoreTarget: HTMLElement | null = null;
  $effect(() => {
    const open = nav.nowPlayingOpen || (queueOverlay && nav.queueOpen);
    if (open) {
      const active = document.activeElement;
      if (restoreTarget === null && active instanceof HTMLElement && active !== document.body) {
        restoreTarget = active;
      }
    } else if (restoreTarget !== null) {
      const target = restoreTarget;
      restoreTarget = null;
      if (target.isConnected) target.focus();
    }
  });

  $effect(() => {
    const media = window.matchMedia("(max-width: 1080px)");
    const sync = () => {
      if (!railTouched) sidebarRail = media.matches;
    };
    sync();
    media.addEventListener("change", sync);
    return () => media.removeEventListener("change", sync);
  });

  function toggleSidebarRail() {
    railTouched = true;
    sidebarRail = !sidebarRail;
  }

  // Hover-expand queue (ui.hover_panels): resting the pointer on the window's
  // right edge slides the closed queue in as the floating overlay; it leaves
  // once the pointer is out of its box. Tracked from window pointer moves
  // against the overlay's known box rather than its enter/leave events, which
  // a panel sliding in under a still pointer may never fire.
  const queuePeek = createHoverIntent({
    openMs: QUEUE_PEEK_OPEN_MS,
    closeMs: QUEUE_PEEK_CLOSE_MS,
    isHeld: () => menu.open !== null,
  });
  const queuePeekEnabled = $derived(
    appShown && appearance.hoverPanels && !appearance.rackShell && !mini.active && !nav.queueOpen,
  );
  $effect(() => {
    if (!queuePeekEnabled) untrack(() => queuePeek.reset());
  });
  $effect(() => {
    if (!queuePeekEnabled) return;
    // The card stands off the window edge by --float-gap; that strip counts
    // as part of it.
    const inset = queueCard
      ? parseFloat(getComputedStyle(document.documentElement).getPropertyValue("--float-gap")) || 0
      : 0;
    const onMove = (event: PointerEvent) => {
      const width = window.innerWidth;
      const reach = queuePeek.open ? appearance.queueWidth + inset : QUEUE_PEEK_EDGE_PX;
      if (event.clientX < width - reach) {
        queuePeek.leave();
        return;
      }
      // The shell, not :root: a floating bar sets its own --player-height.
      const root = getComputedStyle(document.querySelector(".app") ?? document.documentElement);
      const view = {
        width,
        height: window.innerHeight,
        top: queuePeek.open ? 0 : parseFloat(root.getPropertyValue("--titlebar-h")) || 0,
        bottom: parseFloat(root.getPropertyValue("--player-height")) || 0,
      };
      // A held button is a drag (the page scrollbar sits on this edge).
      const blocked = !queuePeek.open && (event.buttons !== 0 || dialogs.count > 0);
      if (!blocked && atQueueEdge(event.clientX, event.clientY, view, reach)) queuePeek.enter();
      else queuePeek.leave();
    };
    const onLeaveWindow = () => queuePeek.leave();
    window.addEventListener("pointermove", onMove, { passive: true });
    document.documentElement.addEventListener("mouseleave", onLeaveWindow);
    return () => {
      window.removeEventListener("pointermove", onMove);
      document.documentElement.removeEventListener("mouseleave", onLeaveWindow);
    };
  });

  // Hearts toggled on a paired phone (Track 11) — and echoes of our own
  // toggles, which the store ignores while they are in flight.
  $effect(() => {
    const unlisten = listen<FavoriteChange>(FAVORITE_CHANGED_EVENT, (event) => {
      const { kind, id, favorite } = event.payload;
      favorites.applyExternal(kind, id, favorite);
    });
    return () => {
      unlisten.then((off) => off());
    };
  });

  $effect(() => {
    const unlisten = listen<SessionExpired>("session_expired", (event) => {
      if (expired) return;
      // With another source in use the queue plays on, so nothing is kept for a re-login.
      if (!gate.expired(event.payload.tidal_only)) {
        resetTidalStores();
        return;
      }
      const snapshot = player.state;
      const current = snapshot.current;
      expired = {
        queue: snapshot.queue,
        index:
          snapshot.current_index ??
          (current
            ? Math.max(0, snapshot.queue.findIndex((item) => item.track_id === current.track_id))
            : 0),
        position: snapshot.position_ms,
        shuffle: snapshot.shuffle,
        repeat: snapshot.repeat,
        playSource: playSource.snapshot(),
        stream: snapshot.stream,
      };
      // The route and its persisted history stay put: after re-login the same
      // account resumes where it was. Multi-account is a non-goal (PM-D6), so a
      // different account inheriting the route is not a case handled here.
      resetTidalStores();
    });
    return () => {
      unlisten.then((off) => off());
    };
  });

  // Each source's state lives in the app's one list (`lib/sources.svelte.ts`, started at
  // boot). A TIDAL page that is open when TIDAL is switched off leaves for Settings.
  $effect(() => {
    if (appShown && !tidalEnabled && isTidalPage(nav.route)) {
      untrack(() => nav.replace({ name: "settings" }));
    }
  });

  $effect(() => {
    const unlisten = listen<string>(SCROBBLE_AUTH_ERROR_EVENT, (event) => {
      const name = event.payload === "lastfm" ? "Last.fm" : "ListenBrainz";
      toasts.show(t("app.scrobbleReconnect", { service: name }), { severity: "error" });
    });
    return () => {
      unlisten.then((off) => off());
    };
  });

  /// "After this track" (update flow spec UF-D11): the sleep timer's fade, then
  /// the queue moves to the next item, paused at its start, so the relaunched
  /// build continues from there. False when nothing follows.
  async function finishTrackForUpdate(): Promise<boolean> {
    await api.fadeAndPause(SLEEP_FADE_MS);
    await new Promise((resolve) => setTimeout(resolve, SLEEP_FADE_MS + 250));
    const playback = player.state;
    const index = playback.current_index ?? -1;
    const count = playback.queue.length;
    if (index < 0 || count === 0) return false;
    const next =
      playback.repeat === "one" ? index : index + 1 < count ? index + 1 : playback.repeat === "all" ? 0 : null;
    if (next === null) return false;
    await api.restoreSession($state.snapshot(playback.queue), next, 0, playback.shuffle, playback.repeat);
    return true;
  }

  // Updates (the caption badge, the sheet, Settings → Updates): the startup
  // check's toast, a found update kept across a page reload, and What's new
  // after an update.
  $effect(() => {
    void updates.attach({
      toast: (message, action) => toasts.show(message, action ? { action } : {}),
      playing: () => player.state.playing,
      finishTrack: finishTrackForUpdate,
    });
    void updates.announceWhatsNew();
    return () => updates.detach();
  });

  // The desktop's colours changed (Linux): Studio's Desktop tone follows.
  $effect(() => {
    const unlisten = listen<DesktopColors>(DESKTOP_COLORS_EVENT, (event) => {
      appearance.desktopColorsChanged(event.payload);
    });
    return () => {
      unlisten.then((off) => off());
    };
  });

  // The desktop's accent colour changed: a look that uses it follows.
  $effect(() => {
    const unlisten = listen<string | null>(SYSTEM_ACCENT_EVENT, (event) => {
      appearance.systemAccentChanged(event.payload);
    });
    return () => {
      unlisten.then((off) => off());
    };
  });

  // Windows' transparency effects, energy saver or contrast theme changed: Glass follows.
  $effect(() => {
    const unlisten = listen<WindowMaterial>(WINDOW_MATERIAL_EVENT, (event) => {
      appearance.windowMaterialChanged(event.payload);
    });
    return () => {
      unlisten.then((off) => off());
    };
  });

  $effect(() => {
    const unlisten = listen<TrackRef>(SCROBBLE_SCROBBLED_EVENT, (event) => {
      scrobbled.mark(event.payload);
    });
    return () => {
      unlisten.then((off) => off());
    };
  });

  // The badge only describes the current play; a track change clears it even
  // while the Now Playing overlay is closed.
  $effect(() => {
    const current = player.state.current?.track_id ?? null;
    if (current !== scrobbled.trackId) scrobbled.clear();
  });

  $effect(() => {
    if (appShown && !playerReady) {
      playerReady = true;
      player.init();
    }
  });

  // The sleep timer rides the same 500 ms position ticks as the seek bar;
  // end-of-track mode fires once the last five seconds begin.
  $effect(() => {
    sleepTimer.observe(
      player.state.position_ms,
      player.state.duration_ms,
      player.state.playing,
      player.state.queue.length,
      player.state.crossfade_ms,
    );
  });

  // An update set to install "after this track" rides the same ticks.
  $effect(() => {
    updates.observe(
      player.state.position_ms,
      player.state.duration_ms,
      player.state.playing,
      player.state.crossfade_ms,
    );
  });

  // Hidden to the tray the app holds position ticks back; end-of-track mode
  // and an update waiting for the track's end need them, so they keep them
  // coming while armed.
  $effect(() => {
    const live = sleepTimer.mode === "end-of-track" || updates.phase === "scheduled";
    void api.setPositionFeedLive(live).catch(() => {});
  });

  $effect(() => {
    if (tidalLive) untrack(() => { void favorites.hydrate(); void later.hydrate(); });
  });

  $effect(() => {
    if (tidalLive) untrack(() => collection.ensureRoot());
  });

  // Track lists read the quality display setting and the TIDAL formats learned from
  // playback (UP-D3, UP-D4); the playing stream teaches its format at once.
  $effect(() => {
    qualityPref.mode = qualityDisplay;
  });
  $effect(() => {
    const ref = player.state.current?.track_id;
    const stream = player.state.stream;
    untrack(() => tidalFormats.learn(ref, stream));
  });

  $effect(() => {
    if (appShown) {
      untrack(() => void tidalFormats.load());
      api
        .getConfig()
        .then((config) => {
          qualityDisplay = config.ui.quality_display;
          searchScope.load(config.ui.search_scope);
          shortcutKeys.load(config.shortcuts);
        })
        .catch(() => {});
    }
  });

  // One-time boot reads, untracked: `appearance.init` reads the look's state
  // before its first await (`apply()`), so a tracked effect re-ran it, with
  // another config read and another pair of media listeners, on every
  // appearance change.
  $effect(() => {
    untrack(() => {
      void appearance.init();
      void trackFlags.init();
      void perf.init();
      void fieldLog.init();
      void mini.init();
      void showConfigProblem(toasts);
    });
  });

  // The preview's field log (off in release builds): which page each UI row
  // came from, and the tray's "Mark a problem".
  $effect(() => {
    fieldLog.setRoute(nav.route.name);
  });

  $effect(() => {
    const unlisten = listen<number>(FIELD_MARK_REQUESTED_EVENT, (event) => {
      fieldLog.trayMarker(event.payload);
    });
    return () => {
      unlisten.then((off) => off());
    };
  });

  $effect(() => {
    if (!booting) perf.mark("ui_ready");
  });

  // index.html's boot screen covers the window until the first real view.
  $effect(() => {
    if (!booting) dismissBootScreen();
  });

  $effect(() => {
    if (!perf.active) return;
    const bridge = {
      goto: (name: string) => nav.goto({ name } as never),
      scrollTracks: (px: number) =>
        document.querySelector<HTMLElement>("[data-perf-scroll]")?.scrollBy({ top: px }),
      setFilter: (text: string) => {
        const input = document.querySelector<HTMLInputElement>("[data-perf-filter]");
        if (!input) return false;
        input.value = text;
        input.dispatchEvent(new Event("input", { bubbles: true }));
        return true;
      },
      loadSyntheticTracks: (count: number) => {
        if (!perfHooks.loadSyntheticTracks) return false;
        perfHooks.loadSyntheticTracks(count);
        return true;
      },
      measureFilter: async (text: string) => {
        const input = document.querySelector<HTMLInputElement>("[data-perf-filter]");
        if (!input) return false;
        const started = performance.now();
        input.value = text;
        input.dispatchEvent(new Event("input", { bubbles: true }));
        await new Promise<void>((resolve) => requestAnimationFrame(() => resolve()));
        perf.recordInteraction("filter", performance.now() - started);
        return true;
      },
      measureSort: async (key: "title" | "duration") => {
        if (!perfHooks.toggleViewSort) return false;
        const started = performance.now();
        perfHooks.toggleViewSort(key);
        await new Promise<void>((resolve) => requestAnimationFrame(() => resolve()));
        perf.recordInteraction("sort", performance.now() - started);
        return true;
      },
      buildSyntheticQueue: async (count: number) => {
        const items = makeSyntheticTracks(count).map(trackToQueueItem);
        const started = performance.now();
        await api.perfQueueBuild(items);
        perf.recordInteraction("queue", performance.now() - started);
        return true;
      },
      gotoAlbum: (id: number) => {
        nav.goto({ name: "album", id: tidalDtoRef(id) });
        return true;
      },
      albumHookReady: () => typeof perfHooks.measureAlbumOpen === "function",
      measureAlbumOpen: (count: number) => {
        if (!perfHooks.measureAlbumOpen) return false;
        perfHooks.measureAlbumOpen(count);
        return true;
      },
      /// Load a synthetic queue the way a restored session does (paused, no
      /// fetch) and time it until the UI has applied the resulting state: the
      /// command, the engine's state broadcast, IPC and the reducer.
      /// `mixed`: every second item is one of the Local library's (S7-mixed).
      measureQueueLoad: async (count: number, mixed = false) => {
        const local: QueueItem[] = [];
        while (mixed && local.length < count / 2) {
          const page = await api.libraryTracks(LOCAL_SOURCE, {
            sort: "title",
            direction: "ascending",
            page: { offset: local.length, limit: LIBRARY_PAGE },
          });
          if (page.items.length === 0) return false;
          local.push(...page.items.slice(0, count / 2 - local.length).map(rowToQueueItem));
        }
        const synthetic = makeSyntheticTracks(count - local.length).map(trackToQueueItem);
        const items = mixQueues(synthetic, local);
        const started = performance.now();
        await api.restoreSession(items, 0, 0, false, "off");
        while (player.state.queue.length !== count) {
          await new Promise<void>((resolve) => requestAnimationFrame(() => resolve()));
        }
        perf.recordInteraction("queue", performance.now() - started);
        return true;
      },
      /// Drag the volume slider through `steps` input events, one per frame,
      /// ending with a change (release), then restore the starting volume.
      sweepVolume: async (steps: number) => {
        const input = document.querySelector<HTMLInputElement>("[data-perf-volume]");
        if (!input) return false;
        const start = player.state.volume;
        for (let i = 0; i <= steps; i++) {
          input.value = String(Math.abs(Math.sin((i / steps) * Math.PI * 2)));
          input.dispatchEvent(new Event("input", { bubbles: true }));
          await new Promise<void>((resolve) => requestAnimationFrame(() => resolve()));
        }
        input.value = String(start);
        input.dispatchEvent(new Event("input", { bubbles: true }));
        input.dispatchEvent(new Event("change", { bubbles: true }));
        return true;
      },
      /// Local's Tracks page has every row and nothing is being prepared (S23).
      listReady: () => perfHooks.listReady?.() ?? false,
      /// Opens a Local album and times it until its tracks are on the page: the route,
      /// the library's answer and the first frame with them (S23).
      openLocalAlbum: async (id: string) => {
        const started = performance.now();
        nav.goto({ name: "album", id: id as AlbumRef });
        while (perfHooks.shownAlbum?.() !== id) {
          if (performance.now() - started > 10_000) return false;
          await new Promise<void>((resolve) => requestAnimationFrame(() => resolve()));
        }
        await new Promise<void>((resolve) => requestAnimationFrame(() => resolve()));
        perf.recordInteraction("album", performance.now() - started);
        return true;
      },
      setMode: (mode: UiMode) => appearance.setMode(mode),
      setTheme: (theme: "dark" | "light" | "system") => appearance.setTheme(theme),
      sampleFrames: (on: boolean) => perf.setFrameSampling(on),
      resetSamples: () => perf.resetSamples(),
    };
    (window as unknown as { __perf?: typeof bridge }).__perf = bridge;
    return () => {
      delete (window as unknown as { __perf?: unknown }).__perf;
    };
  });

  // The login and onboarding need the window's room: mini leaves whenever one shows
  // (logout, session expiry, onboarding and a start_in_mini cold boot all land here).
  $effect(() => {
    if (!booting && leavesMini(gate.view) && mini.active) void mini.exit();
  });

  $effect(() => {
    untrack(() => void boot());
  });

  $effect(() => {
    const gate = createAuthGate({
      listen,
      takeResult: api.authTakeResult,
      onLogin,
      onError: (message) => (authError = message),
    });
    return () => gate.dispose();
  });

  // Docked queue opening: snapshot the page before the rail enters the DOM,
  // then hold + glide it right after the update (lib/queueTransition.ts).
  // Closing is handled by the rail's outro start, when it is still laid out.
  let queueWasOpen = false;
  $effect.pre(() => {
    if (nav.queueOpen && !queueWasOpen && !queueOverlay && !queueCard) {
      prepareOpenGlide(document.getElementById("main"), { glide: !appearance.reducedMotion });
    }
  });
  $effect(() => {
    const open = nav.queueOpen;
    if (open && !queueWasOpen && !queueOverlay && !queueCard) {
      commitOpenGlide(document.getElementById("main"), appearance.queueWidth);
    }
    queueWasOpen = open;
  });

  async function restoreSavedSession() {
    try {
      // Read first, every time: the file goes on its first read, so a later
      // page reload never resumes (update flow spec UF-D12).
      const resume = await api.takeUpdateResume().catch(() => false);
      const session = await api.getRestoredSession();
      if (!session) return;
      if (session.queue.length === 0) {
        playSource.restore(null);
        return;
      }
      await player.restore(
        session.queue,
        session.current_index,
        session.position_ms,
        session.shuffle,
        session.repeat,
        session.stream ?? null,
      );
      playSource.restore(parseSavedPlayFrom(session.play_from) ?? legacyPlaylistSource(session.play_source));
      // Just updated with music playing: continue where it left off.
      if (resume) await player.playPause();
    } catch (e) {
      error = String(e);
    }
  }

  async function onLogin() {
    authError = "";
    clearPagerCache();
    clearViewCache();
    clearPlaylistCovers();
    error = "";
    // Inline and onboarding sign-ins keep the live queue; only the full-screen login restores one.
    if (gate.view !== "login") {
      gate.signedIn();
      return;
    }
    const restore = expired;
    expired = null;
    if (restore) {
      try {
        await player.restore(
          restore.queue,
          restore.index,
          restore.position,
          restore.shuffle,
          restore.repeat,
          restore.stream,
        );
        playSource.restore(restore.playSource);
      } catch (e) {
        error = String(e);
      }
    } else {
      await restoreSavedSession();
    }
    gate.signedIn();
    gate.enterApp();
  }

  /// TIDAL's stores drop what they hold when its session ends (expiry or sign-out).
  function resetTidalStores() {
    favorites.reset();
    later.reset();
    collaboratorsDialog.reset();
    playlistActions.reset();
    collection.reset();
    collectionActions.reset();
    trackFlags.reset();
  }

  async function onLogout() {
    try {
      await api.authLogout();
    } catch (e) {
      toasts.show(errorMessage(e), { severity: "error" });
    }
    await afterSignOut();
  }

  /// What a sign-out leaves behind: TIDAL's caches and stores, and the view the gate gives now.
  /// Log out runs it after `auth_logout`; removing TIDAL from Settings → Sources runs it alone,
  /// since that removal has signed TIDAL out already (V2-D38).
  async function afterSignOut() {
    clearPagerCache();
    clearViewCache();
    clearPlaylistCovers();
    resetTidalStores();
    // The start gate decides what shows now: the login when TIDAL is the only source in use,
    // else the app, where TIDAL's pages show the inline sign-in.
    let answer: AppGate | null = null;
    try {
      answer = await api.getAppGate();
    } catch {
      answer = null;
    }
    if (gate.signedOut(answer) === "login") nav.reset();
  }

  /// The library notice's button: Settings at the library's backups (V2-D31, T30).
  function openBackups() {
    settingsJump.request("library-backups");
    nav.goto({ name: "settings" });
  }

  /// The Welcome screen's features this shell has a place for. Rack has no sidebar to arrange, and
  /// its amplifier has no output menu.
  const welcomeLandings = $derived<readonly FeatureId[]>(
    appearance.rackShell ? ["music", "playlists", "mixes"] : ["music", "sidebar", "connect", "playlists", "mixes"],
  );

  /// The Welcome screen opened by itself and has closed: say where to find it again, once no dialog is
  /// open. The new playlist's would outlast the toast, and a click on the toast would close it.
  let sayFindAgain = $state(false);
  $effect(() => {
    if (!sayFindAgain || dialogs.count > 0) return;
    untrack(() => {
      sayFindAgain = false;
      toasts.show(t("welcome.findAgain"));
    });
  });

  /// The Welcome screen closed; `landing` is the feature to try in the app itself.
  async function leaveWelcome(landing: FeatureId | null) {
    const say = updates.closeWelcome();
    if (landing !== null) await tryFeature(landing);
    // What it opened is on the screen by now.
    await tick();
    sayFindAgain = say;
  }

  async function tryFeature(landing: FeatureId) {
    // The app behind stops being inert first, or the place could not take the focus.
    await tick();
    nav.closeNowPlaying();
    switch (landing) {
      case "music":
        openLocalSetup(nav);
        break;
      case "sidebar":
        // Arranging needs the full sidebar; from here on its width is the user's choice.
        railTouched = true;
        sidebarRail = false;
        arrangeRequest.ask();
        break;
      case "connect":
        if (player.state.current) {
          outputMenuRequest.ask();
        } else {
          // No track, no quality badge: the same devices are in Settings, under the outputs.
          settingsJump.request("device");
          nav.goto({ name: "settings" });
        }
        break;
      case "playlists":
        playlistActions.openCreateOxitide();
        break;
      case "mixes":
        nav.goto({ name: "local-mixes" });
        break;
    }
  }

  /// Setup is finished (Onboarding wrote `[ui] onboarded`): the app shows, on the default
  /// source's first page.
  async function onOnboardingDone() {
    let defaultSource = "tidal";
    try {
      defaultSource = (await api.getConfig()).sources.default;
    } catch {
      // The start page falls back to TIDAL's, as before the setting existed.
    }
    gate.enterApp();
    nav.reset();
    nav.replace(startRouteFor(defaultSource));
  }

  /// The start: the restored session, the gate and the sources (`startSourceGate`), then the
  /// saved queue once the app shows. The full-screen login restores it after its sign-in.
  async function boot() {
    // First, so the page listens when the backend offers a reattach (it offers once).
    void cast.start();
    sources.start();
    // OxiTide's own playlists depend on no source: the sidebar and the picker read them
    // from the start, even with TIDAL signed out (its pages are replaced by a sign-in).
    oxitidePlaylists.start();
    deletedPlaylists.start();
    // The tag health count (the sidebar entry and Settings' card) is read from the start; the
    // backend answers empty while Local is off or not set up.
    tagHealth.start();
    // The OS's 12- or 24-hour clock, read now and whenever the window regains focus.
    systemClock.start();
    error = await startSourceGate(gate, {
      authRestore: () => api.authRestore(),
      getAppGate: () => api.getAppGate(),
      getSources: () => api.getSources(),
    });
    if (gate.view === "app") await restoreSavedSession();
    booting = false;
  }

  /// Side buttons can fire both mousedown and auxclick for one press; ignore
  /// repeats inside this window so navigation happens exactly once.
  let sideButtonAt = 0;

  async function focusSearch() {
    // Home's field when Home shows one (spec 2026-11-17 SD-D5), else Explore's.
    const onHomeField = nav.route.name === "home" && homeSearch().shown;
    if (nav.route.name !== "explore" && !onHomeField) nav.goto({ name: "explore" });
    await tick();
    document.getElementById("search-input")?.focus();
  }

  function currentEscapeTarget() {
    return escapeTarget({
      menuOpen: menu.open !== null,
      miniActive: mini.active,
      miniQueueOpen: mini.queueOpen,
      nowPlayingOpen: nav.nowPlayingOpen,
      queueOpen: nav.queueOpen,
    });
  }

  function runShortcut(action: ShortcutAction) {
    const state = player.state;
    switch (action) {
      case "play-pause":
        if (state.current) player.playPause();
        break;
      case "seek-back":
        if (state.current) player.seek(Math.max(0, state.position_ms - 5000));
        break;
      case "seek-forward": {
        if (!state.current) break;
        const limit = state.duration_ms > 0 ? state.duration_ms : state.position_ms + 5000;
        player.seek(Math.min(limit, state.position_ms + 5000));
        break;
      }
      case "prev-track":
        if (state.queue.length > 0) player.prev();
        break;
      case "next-track":
        if (state.queue.length > 0) player.next();
        break;
      case "volume-up":
        player.setVolume(Math.min(1, state.volume + 0.05));
        break;
      case "volume-down":
        player.setVolume(Math.max(0, state.volume - 0.05));
        break;
      case "toggle-mute":
        player.toggleMute();
        break;
      case "focus-search":
        void focusSearch();
        break;
      case "search-scope-next":
        searchScope.step(1);
        break;
      case "search-scope-prev":
        searchScope.step(-1);
        break;
      case "history-back":
        nav.back();
        break;
      case "history-forward":
        nav.forward();
        break;
      case "toggle-sidebar":
        toggleSidebarRail();
        break;
      case "toggle-queue":
        if (mini.active) mini.toggleQueue();
        else nav.toggleQueue();
        break;
      case "toggle-now-playing":
        nav.toggleNowPlaying();
        break;
      case "escape":
        switch (currentEscapeTarget()) {
          case "menu":
            menu.close();
            break;
          case "mini-queue":
            mini.toggleQueue();
            break;
          case "exit-mini":
            void mini.exit();
            break;
          case "now-playing":
            nav.closeNowPlaying();
            break;
          case "queue":
            nav.toggleQueue();
            break;
        }
        break;
    }
  }

  /// The mini player stays at 100 % (Rust ignores the zoom there), so the keys
  /// do nothing in it rather than change a value nobody can see.
  function runZoom(action: ZoomAction) {
    if (mini.active) return;
    const next =
      action === "zoom-in" ? appearance.zoom + ZOOM_STEP
      : action === "zoom-out" ? appearance.zoom - ZOOM_STEP
      : ZOOM_DEFAULT;
    appearance.setZoom(next).catch((e) => toasts.show(errorMessage(e), { severity: "error" }));
  }

  function onKeydown(event: KeyboardEvent) {
    // A component already handled this key (slider, tabs, menu, row focus):
    // acting on it globally too would double-seek or double-step.
    if (event.defaultPrevented) return;
    // Preview builds: "Mark a problem" works everywhere, sign-in and typing included.
    if (fieldLog.active && isMarkProblemShortcut(event)) {
      event.preventDefault();
      void fieldLog.requestMarker("shortcut");
      return;
    }
    // Zoom also works on the sign-in screen and while typing.
    const zoom = matchZoomShortcut(event);
    if (zoom) {
      event.preventDefault();
      runZoom(zoom);
      return;
    }
    if (!appShown) return;
    const overlayOpen = dialogs.count > 0;
    const action = matchShortcut(event, { overlayOpen, shortcuts: shortcutKeys.table });
    if (!action) {
      // A held Space is ignored as a toggle, but it must not scroll the page
      // once a track is loaded.
      if (event.key === " " && event.repeat && player.state.current) event.preventDefault();
      return;
    }
    if (action === "escape" && currentEscapeTarget() === null) return;
    // Back and Forward would turn the page behind an open dialog.
    if (overlayOpen && (action === "history-back" || action === "history-forward")) {
      event.preventDefault();
      return;
    }
    if (
      !isShortcutHandled(action, {
        hasCurrent: player.state.current !== null,
        hasQueue: player.state.queue.length > 0,
        hasSidebar: !mini.active && !appearance.rackShell,
        hasScope: !mini.active && !overlayOpen && searchScope.canStep && scopeOptions(sources.list).length > 0,
        hasNowPlaying: !mini.active && (nav.nowPlayingOpen || player.state.current !== null),
      })
    ) {
      return;
    }
    event.preventDefault();
    runShortcut(action);
  }

  /// The top band is the title bar under custom chrome: a press on anything
  /// that is not a control drags the window, a double-click maximizes (not in
  /// the mini player, which has no maximize).
  function onTitlebarPress(event: MouseEvent) {
    if (!customChrome || event.button !== 0) return;
    if (!isDragTarget(event.target, event.clientY)) return;
    event.preventDefault();
    const win = getCurrentWindow();
    if (event.detail === 2) {
      if (!(appShown && mini.active)) void win.toggleMaximize();
    } else {
      void win.startDragging();
    }
  }

  function onSideButton(event: MouseEvent) {
    if (!appShown) return;
    if (event.button !== 3 && event.button !== 4) return;
    event.preventDefault();
    if (dialogs.count > 0) return; // as for the keys
    const now = Date.now();
    if (now - sideButtonAt < 50) return;
    sideButtonAt = now;
    if (event.button === 3) nav.back();
    else nav.forward();
  }
</script>

{#if booting}
  <!-- index.html's #boot screen shows the loader until booting ends. -->
{:else if gate.view === "onboarding"}
  <Onboarding
    sources={gate.sources}
    tidalSignedIn={gate.tidalSignedIn}
    {authError}
    onTidalSignedIn={onLogin}
    onSources={(next) => gate.setSources(next)}
    onDone={onOnboardingDone}
  />
{:else if gate.view === "login"}
  {#if error}<p style="color:var(--danger);padding:0 24px">{error}</p>{/if}
  <Login
    onLogin={onLogin}
    message={gate.sessionExpired ? t("app.sessionExpired") : ""}
    {authError}
  />
{:else}
  {#if appearance.backdropArt}<Backdrop {player} />{/if}
  {#if mini.active}
    <div class="mini-layer" inert={dialogs.count > 0}>
      <!-- Rack has its own mini player (9.5c); same sanctioned branch (RK-D1). -->
      {#if appearance.rackShell}
        <RackMini {player} {favorites} {mini} />
      {:else}
        <Mini {player} {favorites} {mini} />
      {/if}
    </div>
  {:else if appearance.rackShell}
    <!-- Hi-Fi Rack: the one sanctioned shell branch (Rack spec RK-D1). -->
    <div class="rack-layer" inert={dialogs.count > 0}>
      <RackShell
        {nav}
        {player}
        {favorites}
        {playlistActions}
        {collection}
        {collectionActions}
        {toasts}
        {qualityDisplay}
        {mini}
        {sleepTimer}
        {error}
        {onLogout}
        tidalSignedIn={gate.tidalSignedIn}
        onSignedIn={onLogin}
        onTidalRemoved={afterSignOut}
        onQualityDisplay={(mode) => (qualityDisplay = mode)}
      />
      {#if inlineSignIn}
        <div class="rack-signin">
          <TidalSignInPanel intro={t("signin.inlineIntro")} onLogin={onLogin} {authError} />
        </div>
      {/if}
      <TrackInfoHost {nav} />
      <PlaylistPicker actions={playlistActions} onnavigate={(id) => nav.goto({ name: "playlist", id })} />
      <CollaboratorsDialog {toasts} />
      <TagEditor />
      <M3u8Report />
      <CollectionDialogs actions={collectionActions} />
    </div>
  {:else}
  {#snippet queueResize()}
    <div
      class="queue-resize"
      onpointerdown={startQueueDrag}
      onkeydown={onQueueResizeKeydown}
      tabindex="0"
      role="slider"
      aria-label={t("app.queueWidth")}
      aria-valuemin={QUEUE_WIDTH_MIN}
      aria-valuemax={QUEUE_WIDTH_MAX}
      aria-valuenow={appearance.queueWidth}
      aria-valuetext={t("app.pixels", { count: appearance.queueWidth })}
    ></div>
  {/snippet}
  <div
    class="app"
    data-sidebar={sidebarRail ? "rail" : "full"}
    data-now-playing={nav.nowPlayingOpen}
    data-player={barFloats ? "floating" : "docked"}
    inert={dialogs.count > 0}
  >
    <a class="skip-link" href="#main">{t("app.skipToContent")}</a>
    <Sidebar
      {nav}
      rail={sidebarRail}
      hoverExpand={appearance.hoverPanels}
      onToggleRail={toggleSidebarRail}
      {collection}
      {playlistActions}
      actions={collectionActions}
      playing={player.state.playing}
      nowSource={player.state.current ? refSource(player.state.current.track_id) : null}
      onError={(failure) => toasts.show(errorMessage(failure), { severity: "error" })}
      updateCard={!customChrome}
    />
    <main class="main" id="main" tabindex="-1">
      {#if error}<p style="color:var(--danger)">{error}</p>{/if}
      {#if inlineSignIn}
        <TidalSignInPanel intro={t("signin.inlineIntro")} onLogin={onLogin} {authError} />
      {:else}
        <RoutedPage
          {nav}
          {player}
          {favorites}
          {playlistActions}
          {collection}
          {collectionActions}
          {toasts}
          {qualityDisplay}
          scroller={() => document.getElementById("main")}
          {onLogout}
          tidalSignedIn={gate.tidalSignedIn}
          onSignedIn={onLogin}
          onTidalRemoved={afterSignOut}
          onQualityDisplay={(mode) => (qualityDisplay = mode)}
        />
      {/if}
    </main>
    {#if nav.queueOpen}
      {#if queueOverlay}
        <div
          class="queue-backdrop"
          onclick={() => nav.toggleQueue()}
          aria-hidden="true"
          transition:fade|global={{ duration: appearance.reducedMotion ? 120 : GLIDE_MS }}
        ></div>
        <aside class="queue floating" transition:queueFloat|global={{ reduced: appearance.reducedMotion }}>
          <QueueRail {player} {toasts} {favorites} {playlistActions} go={(route) => { nav.toggleQueue(); goFromChrome(route); }} />
        </aside>
      {:else if queueCard}
        <!-- Non-modal like the docked rail: no backdrop, the page stays live
             beside it, and name links leave it open. -->
        <aside class="queue floating card" transition:queueCardTransition|global={{ reduced: appearance.reducedMotion }}>
          {@render queueResize()}
          <QueueRail {player} {toasts} {favorites} {playlistActions} go={goFromChrome} />
        </aside>
      {:else}
        <aside
          class="queue"
          transition:queueDock|global={{ reduced: appearance.reducedMotion }}
          onintrostart={startPendingGlide}
          onoutrostart={(e) =>
            holdPage(document.getElementById("main"), e.currentTarget, 0, {
              glide: !appearance.reducedMotion,
            })}
          onintroend={releasePageHold}
          onoutroend={releasePageHold}
        >
          {@render queueResize()}
          <QueueRail {player} {toasts} {favorites} {playlistActions} go={goFromChrome} />
        </aside>
      {/if}
    {:else if queuePeek.open && queueCard}
      <aside
        class="queue floating card"
        transition:queueCardTransition|global={{ reduced: appearance.reducedMotion, duration: QUEUE_PEEK_SLIDE_MS }}
      >
        <QueueRail {player} {toasts} {favorites} {playlistActions} go={(route) => { queuePeek.reset(); goFromChrome(route); }} />
      </aside>
    {:else if queuePeek.open}
      <aside
        class="queue floating"
        transition:queueFloat|global={{ reduced: appearance.reducedMotion, duration: QUEUE_PEEK_SLIDE_MS }}
      >
        <QueueRail {player} {toasts} {favorites} {playlistActions} go={(route) => { queuePeek.reset(); goFromChrome(route); }} />
      </aside>
    {/if}
    <PlayerBar {player} {qualityDisplay} {favorites} {nav} {mini} {sleepTimer} {toasts} {playlistActions} floating={barFloats} />
    <TrackInfoHost {nav} />
    <PlaylistPicker actions={playlistActions} onnavigate={(id) => nav.goto({ name: "playlist", id })} />
    <CollaboratorsDialog {toasts} />
    <TagEditor />
    <M3u8Report />
    <CollectionDialogs actions={collectionActions} />
  </div>
  {/if}
  {#if !mini.active}
    <NoticeArea
      tidalSignedIn={gate.tidalSignedIn}
      onSignedIn={onLogin}
      onOpenBackups={openBackups}
    />
  {:else if cast.offer !== null}
    <!-- The mini player has no notice area; a reattach still needs an answer. -->
    <div class="mini-reattach">
      <CastReattachBanner device={cast.offer} onanswer={(reconnect) => void cast.reattach(reconnect)} />
    </div>
  {/if}
  <div class="grain" aria-hidden="true"></div>
  {#if appearance.oneko && !appearance.reducedMotion}<Neko />{/if}
{/if}

<svelte:window
  onkeydown={onKeydown}
  onmousedown={(e) => {
    onSideButton(e);
    onTitlebarPress(e);
  }}
  onauxclick={onSideButton}
/>
<!-- Over every view and shell: the backend waits for this answer before it quits. -->
{#if cast.quit !== null}
  <CastQuitDialog device={cast.quit} onanswer={(choice, remember) => void cast.answerQuit(choice, remember)} />
{/if}
<GlassFilters />
{#if appearance.material === "wallpaper"}<Wallpaper />{/if}
<ToastHost {toasts} />
<TrackAnnouncer />
<DragGhost />
{#if customChrome}<WindowControls maximizable={!(appShown && mini.active)} />{/if}
{#if customChrome && !(appShown && mini.active)}<UpdateBadge {updates} placement="caption" />{/if}
{#if appShown && !booting && !mini.active && updates.welcome}
  <Welcome
    version={`${WELCOME_MAJOR}.0`}
    landings={welcomeLandings}
    onshown={updates.welcomeShown}
    onnotes={updates.openWelcomeNotes}
    onclose={(landing) => void leaveWelcome(landing)}
  />
{/if}
<UpdateSheet {updates} />
<ContextMenu {menu} />
<PerfHud />
{#if fieldLog.pendingMarker !== null}
  <MarkProblemDialog
    onsave={(note) => {
      fieldLog
        .saveNote(note)
        .then(() => toasts.show(t("fieldLog.saved"), { severity: "success" }))
        .catch((e) => toasts.show(errorMessage(e), { severity: "error" }));
    }}
    oncancel={() => {
      fieldLog.dismissMarker();
      toasts.show(t("fieldLog.saved"), { severity: "success" });
    }}
  />
{/if}

<style>
  .mini-reattach {
    position: fixed;
    top: calc(var(--titlebar-h, 0px) + 8px);
    left: 8px;
    right: 8px;
    z-index: 6;
  }
  /* Rack's shell has no page area of its own for the sign-in, so the sign-in covers the layer
     while TIDAL's pages are open with TIDAL signed out. */
  .rack-signin {
    position: fixed;
    inset: 0;
    z-index: 8;
    display: grid;
    align-content: center;
    padding: 24px;
    overflow-y: auto;
    background: var(--bg);
  }
</style>
