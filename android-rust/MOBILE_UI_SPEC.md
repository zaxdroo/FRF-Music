# FRF Music — 1:1 Pure-Rust Android Mobile UI Specification

Canonical design, layout, visual token, gesture, and behavioral specification for the pure-Rust Android port (`c:\FRF\android-rust`). Synthesizes 1:1 parity from the mobile React/Capacitor UI (`c:\FRF\src\`), Android resources (`c:\FRF\android\app\src\main\res\`), and newly added native PC Rust details (`c:\FRF\pc-rust-native\src\`).

All spatial units are **dp** (egui logical points = `physical_px / density`) and font sizes are **sp**. Minimum interactive touch target on mobile is **44×44 dp** (settings/sheet list rows **≥48 dp**).

---

## 1. Theme System, Backdrops, Album Art Tinting & Typography

### 1.1 All 13 Themes (`src/utils/theme.ts` & `pc-rust-native/src/theme.rs`)

| # | Theme ID | Display Label | Primary (Bg) | Surface | Card | Highlight / Accent | Text Primary | Text Secondary | Text Inverse | Border | Picker Dot |
|---|---|---|---|---|---|---|---|---|---|---|---|
| 1 | `black-white` | Classic Black | `#000000` (0,0,0) | `#0a0a0a` (10,10,10) | `#121212` (18,18,18) | `#ffffff` (255,255,255) | `#ffffff` (255,255,255) | `#a3a3a3` (163,163,163) | `#000000` (0,0,0) | `#262626` (38,38,38) | `#ffffff` |
| 2 | `cyberpunk-neon` | Cyberpunk Neon | `#090414` (9,4,20) | `#14092b` (20,9,43) | `#1f0e42` (31,14,66) | `#00f0ff` (0,240,255) | `#00f0ff` (0,240,255) | `#d8b4fe` (216,180,254) | `#090414` (9,4,20) | `#7e22ce` (126,34,206) | `#22d3ee` |
| 3 | `midnight-blue` | Midnight Blue | `#020b1f` (2,11,31) | `#071738` (7,23,56) | `#0c2352` (12,35,82) | `#38bdf8` (56,189,248) | `#38bdf8` (56,189,248) | `#93c5fd` (147,197,253) | `#020b1f` (2,11,31) | `#1e3a8a` (30,58,138) | `#38bdf8` |
| 4 | `sunset-crimson` | Sunset Crimson | `#18040a` (24,4,10) | `#2b0813` (43,8,19) | `#3f0d1c` (63,13,28) | `#fb7185` (251,113,133) | `#fb7185` (251,113,133) | `#fca5a5` (252,165,165) | `#18040a` (24,4,10) | `#881337` (136,19,55) | `#f43f5e` |
| 5 | `emerald-matrix` | Emerald Matrix | `#02170d` (2,23,13) | `#062b18` (6,43,24) | `#0a3f24` (10,63,36) | `#34d399` (52,211,153) | `#34d399` (52,211,153) | `#6ee7b7` (110,231,183) | `#02170d` (2,23,13) | `#065f46` (6,95,70) | `#34d399` |
| 6 | `violet-aura` | Violet Aura | `#130426` (19,4,38) | `#20073d` (32,7,61) | `#310b5b` (49,11,91) | `#c084fc` (192,132,252) | `#c084fc` (192,132,252) | `#e9d5ff` (233,213,255) | `#130426` (19,4,38) | `#6b21a8` (107,33,168) | `#c084fc` |
| 7 | `solar-amber` | Solar Amber | `#1c0d03` (28,13,3) | `#301705` (48,23,5) | `#452208` (69,34,8) | `#fbbf24` (251,191,36) | `#fbbf24` (251,191,36) | `#fde68a` (253,230,138) | `#1c0d03` (28,13,3) | `#78350f` (120,53,15) | `#fbbf24` |
| 8 | `nordic-frost` | Nordic Frost | `#041226` (4,18,38) | `#092140` (9,33,64) | `#0e315c` (14,49,92) | `#38bdf8` (56,189,248) | `#e0f2fe` (224,242,254) | `#7dd3fc` (125,211,252) | `#041226` (4,18,38) | `#0284c7` (2,132,199) | `#7dd3fc` |
| 9 | `obsidian-gold` | Obsidian Gold | `#0b0a07` (11,10,7) | `#17140e` (23,20,14) | `#242016` (36,32,22) | `#fbbf24` (251,191,36) | `#fef3c7` (254,243,199) | `#fde68a` (253,230,138) | `#0b0a07` (11,10,7) | `#b45309` (180,83,9) | `#f59e0b` |
| 10 | `forest-emerald` | Forest Emerald | `#021c10` (2,28,16) | `#05331e` (5,51,30) | `#0a4f2e` (10,79,46) | `#10b981` (16,185,129) | `#a7f3d0` (167,243,208) | `#6ee7b7` (110,231,183) | `#021c10` (2,28,16) | `#047857` (4,120,87) | `#10b981` |
| 11 | `amoled-pitch` | Amoled Pitch Black | `#000000` (0,0,0) | `#050505` (5,5,5) | `#0d0d0d` (13,13,13) | `#ffffff` (255,255,255) | `#ffffff` (255,255,255) | `#888888` (136,136,136) | `#000000` (0,0,0) | `#222222` (34,34,34) | `#ffffff` |
| 12 | `cherry-blossom` | Cherry Blossom | `#1a0610` (26,6,16) | `#2b091c` (43,9,28) | `#420f2b` (66,15,43) | `#f43f5e` (244,63,94) | `#fecdd3` (254,205,211) | `#fda4af` (253,164,175) | `#1a0610` (26,6,16) | `#be123c` (190,18,60) | `#fb7185` |
| 13 | `custom` (`useCustomColors: true`) | Custom Colors | `customBackground` | `blend(primary, #fff, 0.05)` | `blend(primary, #fff, 0.09)` | `customAccent` | Base `textPrimary` (`#fff`) | Base `textSecondary` | `lum(highlight) > 145 ? #000 : #fff` | `with_alpha(highlight, 89)` (35%) | User swatch |

- **Custom Accent Quick Swatches**: `#8b5cf6`, `#38bdf8`, `#fb7185`, `#34d399`, `#fbbf24`, `#ffffff`.
- **Luminance Contrast Rule**: `lum = 0.299*R + 0.587*G + 0.114*B`; if `lum > 145.0` then `text_inverse = #000000`, else `#ffffff`.
- **Overlay Transparency Rule**: `overlay_transparency` clamped to `0%..90%` (`0.0..0.85` slider, `0.05` step); `alpha = 1.0 - transparency`. Pop-up modals/sheets (`--bg-solid`) stay opaque (`alpha = 1.0`) unless Liquid Glass is active.

### 1.2 Liquid Glass Backdrop & Surface Rules (`LiquidGlassBackdrop.tsx` + `index.css` + `ui.rs:1405-1410`)

When `settings.liquid_glass == true`:
- **Backdrop Layer** (rendered behind all tabs, before AnimatedBackground):
  1. If a track is playing with artwork: draw scaled `1.5×` cover with soft blur + `70%` opacity; fallback dark vertical tint `with_alpha(art.dark, 175)` → `with_alpha(pal.primary, 225)`.
  2. Two slowly drifting luminous blobs:
     - Blob 1 (top-left `0.28 + 0.12*sin(0.25t)`, `0.22 + 0.10*cos(0.31t)`): dominant `art.rgb` (fallback `rgb(120,120,255)`), concentric radial soft circles at radii `0.45w @ alpha 24`, `0.30w @ alpha 36`, `0.18w @ alpha 48` (CSS: `75vmax`, `blur(40px)`, 26s drift).
     - Blob 2 (bottom-right `1 - (0.24 + 0.12*cos(0.22t))`, `1 - (0.20 + 0.12*sin(0.29t))`): `art.accent` (fallback `#7c8cff`), concentric radial circles same stops (CSS: 34s alternate-reverse drift).
  3. Dark legibility veil over backdrop: `rgba(0, 0, 0, 0.45)` (alpha `115`).
- **Surface Token Overrides**:
  - `primary`: `rgba(0, 0, 0, 0.18)` (transparent workspace so backdrop shows through)
  - `surface`: `rgba(18, 18, 22, 165)` (CSS `rgba(255,255,255,0.07)` + frosted blur)
  - `card`: `rgba(36, 36, 44, 175)` (CSS `rgba(255,255,255,0.09)` + diagonal sheen `135deg rgba(255,255,255,0.10) -> 0.02`)
  - `solid` (modals/sheets): `rgba(28, 28, 32, 0.78)` (`alpha 200`)
  - `border`: `rgba(255, 255, 255, 0.16)` (`alpha 36–41`)
  - `text_primary`: `#ffffff`, `text_secondary`: `rgba(255, 255, 255, 0.68)` (`alpha 174`)
  - **Glass Bars** (`BottomNav`, `MiniPlayer`): vertical gradient `rgba(255,255,255,0.12)` → `rgba(255,255,255,0.05)`, top 1dp specular rim `rgba(255,255,255,0.22)`, bottom 1dp rim `rgba(255,255,255,0.05)`.

### 1.3 AnimatedBackground Modes (`AnimatedBackground.tsx` + `effects.rs`)

Pause all animation updates when app lifecycle is paused/backgrounded; cap frame tick to **~30 fps** when only background animation is active.

| Mode ID | Label | Exact Visual Behavior |
|---|---|---|
| `off` | Off | None |
| `meteors` | Meteor Shower | 64 twinkling white stars (`r 0.55..1.95dp`, accent halo on `r > 1.35`) + 14 diagonal meteors (`dx=speed`, `dy=1.1*speed`, 12-segment tapered tail `#fff -> accent -> transparent`, white core + accent bloom) + periodic fireballs every ~3.6s + up to 180 drifting fading sparks |
| `particles` | Cosmic Dust | 54 slow upward-drifting glowing dots (`r 1.4..4.1dp`, sinusoidal X sway `±24dp`, pulsing alpha `30..115`, `pal.highlight`) |
| `matrix` | Matrix Rain | Vertical columns (`22dp` X step, `16dp` Y step) of monospace hex glyphs `0-9A-F`; bright pale-green head `(210,255,224,215)`, second `(74,222,128,175)`, 9–13 glyph fading green trail `(34,197,94)` |
| `rain` | Rain Drops | 48 slanted rain streaks (`len 14..28dp`, slant `-3dp`, `stroke 1.1dp`, `pal.highlight @ alpha 68` or `#bae6fd @ 50%`) |
| `aurora` | Aurora Waves | 3 slowly orbiting radial glow orbs (`#c084fc` violet, `#38bdf8` sky, `pal.highlight`) + 2 wide sinusoidal ribbon strokes (`42dp` width @ alpha 14) |
| `gradient` | Gradient Flow | Smooth top-down pulsing ambient gradient tinted by `pal.highlight @ alpha 60 -> transparent` |
| `orbs` | Floating Orbs | 5 drifting concentric soft bokeh circles (`r 90..202dp`, `pal.highlight @ alpha 18/22`) |
| `stars` | Starfield | 42 slowly descending twinkling white stars (`r 1.0..2.1dp`, alpha `40..180`) |

### 1.4 Album Art Dynamic Tinting (`artColors.ts` & `covers.rs`)

- **Palette Extraction**: Downsample cover to `40×40`, bucket opaque pixels (`a >= 200`, `0.08 <= l <= 0.95`) into **24 hue buckets** (`s >= 0.18`, weight `w = s * (1 - |l - 0.5| * 1.2)`). Pick highest-weight bucket (`best.w > 4`) else grey average:
  - `rgb`: weighted mean `(r, g, b)`
  - `accent`: colorful → `hsl(h, clamp(s, 0.55..0.90), 0.60)`; grey → `#d4d4d4`
  - `dark`: `hsl(h, colorful ? min(0.60, s) : 0.05, 0.16)`
- **Dynamic Gradient Stops** (when `albumArtColors != false`, default `true`):
  - **MiniPlayer**: horizontal gradient `left: art.dark` → `right: pal.primary`
  - **NowPlayingScreen**: vertical 2-band gradient `0%..36%: art.dark → blend(art.dark, pal.primary, 0.22)` and `36%..100%: blend(art.dark, pal.primary, 0.22) → pal.primary`, plus soft radial glow circle at `(0.28w, 0.44h)` radius `0.42h` `with_alpha(art.rgb, 30)`, plus dark contrast scrim `black@40% -> black@35% -> black@90%`.
  - **LyricsFullscreen**: vertical `art.dark -> pal.primary` + two ambient glow circles `(0.25w, 0.50h) r=0.52h rgb@46` and `(0.78w, 0.30h) r=0.45h accent@28` + scrim `black@75 -> black@155`.
  - **Album Art as Accent** (`albumArtAccent`, default `false`): replaces `pal.highlight` with `art.accent` and recomputes `pal.text_inverse` by luminance rule.

### 1.5 Custom Wallpaper & Animated GIF

- Supports static **PNG / JPG / WebP** and **animated `.gif`** (`<= 960px` max edge, `<= 120` frames, frame delays clamped `20ms..=2000ms`; single-frame/corrupt fallback to static).
- Rendered behind workspace with `object-cover` aspect-fill crop, overlaid with primary color scrim: `alpha = clamp(1.0 - overlay_transparency, 0.15..0.92)`. When wallpaper is active, page base `primary` alpha caps at `min(alpha, 0.75)`.

### 1.6 Five Font Styles & Android System Font Loading

Persisted `settings.font_style` supports the 3 core styles (`sans`, `mono`, `serif`) plus 2 optional expressive mobile variants (`rounded`, `display` — total 5):

| ID | Label | Android System Font (`/system/fonts/`) | Fallback |
|---|---|---|---|
| `sans` (default) | Sans | `Roboto-Regular.ttf` | egui Proportional |
| `mono` | Mono | `DroidSansMono.ttf` / `RobotoMono-Regular.ttf` | egui Monospace |
| `serif` | Serif | `NotoSerif-Regular.ttf` / `DroidSerif-Regular.ttf` | egui Proportional |
| `rounded` | Rounded | `Roboto-Regular.ttf` (paired with softer +0.5sp tracking / rounded pills) or `GoogleSans` if present | `sans` |
| `display` | Display | `RobotoCondensed-Regular.ttf` / `Roboto-Medium.ttf` (bold tight headings) | `sans` |

- **On-Demand Script Fallbacks** (scan active UI language & playing track text to keep RAM low):
  - Indic (`U+0900..=U+0D7F` or `lang == "hi"`): `NotoSansDevanagari-Regular.ttf`
  - CJK (`U+3040..=U+30FF`, `U+4E00..=U+9FFF` or `lang in ["ja","zh"]`): `NotoSansCJK-Regular.ttc`
  - Korean (`U+AC00..=U+D7AF` or `lang == "ko"`): `NotoSansKR-Regular.otf` / `NotoSansCJK-Regular.ttc`
  - Cyrillic/Greek/Arabic/Hebrew: `NotoSans-Regular.ttf` / `NotoNaskhArabic-Regular.ttf`

---

## 2. Mobile Chrome, Safe-Area Insets, BottomNav & MiniPlayer

### 2.1 Safe-Area Insets & Edge-to-Edge System Bars

- `AndroidHeader.tsx` (simulated 12:00/Wifi/98% status bar) and `AndroidNavBar.tsx` (simulated 128×4dp gesture handle) are web-preview mocks and are **NOT** rendered on real Android (`AndroidFrame.tsx` omits them).
- On real Android, the Activity runs edge-to-edge with transparent status & navigation bars and sends `nativeSetInsets(topPx, bottomPx, leftPx, rightPx, imeBottomPx)`.
  - `inset_top = (topPx / density).max(24.0)` (or exact `topPx / density` when `> 0`)
  - `inset_bottom = (bottomPx / density).max(12.0)`
  - `ime_bottom = imeBottomPx / density`
- **Status Bar Icon Style**: Send `{"cmd":"set_status_bar_style","light_icons":true}` (white icons over all 12 dark themes; flip to `false` only if custom background luminance `> 145`).
- **IME Keyboard Awareness**: Whenever `ime_bottom > 0`:
  - Hide `BottomNav` and `MiniPlayer` (or push active bottom sheet / search input up by `ime_bottom`) so focused `TextEdit` fields are always unobstructed.
- **Global Offline Mode Pill**: When `offline_only == true`, display a compact clickable `"OFFLINE"` pill (`pal.highlight` border/tint) in the top header of Home/Search/Library; tapping toggles Offline Mode off (or opens Downloads settings).

### 2.2 Vertical Stack Geometry (`AndroidFrame.tsx`)

```
┌─────────────────────────────────────────┐
│ Status Bar Safe Inset (inset_top)       │  <- transparent, background bleeds behind
├─────────────────────────────────────────┤
│ Active View Workspace (flex-1)          │  <- Home | Search | Library | Settings
│   (ArtistDetail / PlaylistDetail /      │     (detail subviews sit over workspace,
│    Downloads / Liked overlay inside     │      keeping MiniPlayer & BottomNav reachable!)
│    workspace above MiniPlayer)          │
├─────────────────────────────────────────┤
│ MiniPlayer (62.5 dp, when track loaded) │  <- docked directly above BottomNav
├─────────────────────────────────────────┤
│ BottomNav (64 dp + inset_bottom)        │  <- 4 tabs
└─────────────────────────────────────────┘
Overlay Z-order:
  z-40: NowPlayingScreen (full screen)
  z-50: Queue Sheet / Modals / Bottom Sheets
  z-70: TrackOptionsSheet / ContextSheet / Floating Toast (bottom = BottomNav + MiniPlayer + 14dp)
  z-150: LyricsFullscreen (full screen, keep_screen_on = true)
  z-200: Equalizer / Stats / Health / Alarm / Sync / Import / Cast / LyricCard / Licenses
  z-300: WelcomeScreen / AlarmRingingOverlay
```

### 2.3 `BottomNav` Exact Specification (`BottomNav.tsx`)

- **Container**: Full width, `bg: pal.primary` (or Liquid Glass `.glass-bar`), top hairline `1dp` `with_alpha(pal.border, 120)`, padding `top: 8dp`, `bottom: max(inset_bottom, 16dp)`, `horizontal: 8dp`. Total height `~68dp + inset_bottom`.
- **Exact 4 Tabs** (evenly distributed, `flex-1` / equal columns):
  1. `home` — Label `"Home"`, Icon `Home` (`24×24dp`)
  2. `search` — Label `"Search"`, Icon `Search` (`24×24dp`)
  3. `library` — Label `"Library"`, Icon `LibraryBig` (`24×24dp`)
  4. `settings` — Label `"Settings"`, Icon `Settings` (`24×24dp`)
- **Tab Styling**:
  - Active icon pill: `width: ~72–80dp` (`px: 28dp`), `height: 36dp` (`py: 6dp`), `CornerRadius::same(18)`, fill `pal.card` (subtle elevation), icon `24dp` in `pal.highlight` (pop animation `0.86 -> 1.14 -> 1.06` over 320ms).
  - Inactive icon pill: transparent fill, icon `24dp` in `pal.text_primary`.
  - Label below pill (`gap: 4–6dp`): `13sp` SemiBold, `pal.highlight` when active, `pal.text_primary` when inactive.
  - **Tap Behavior**: Always closes `ArtistDetailView` / detail subview if tapping the already-active tab, switches `active_tab`, and emits subtle `haptic("tick")`.

### 2.4 Docked `MiniPlayer` Exact Specification (`MiniPlayer.tsx` + `ui.rs:11087`)

- **Visibility**: Rendered whenever `current_track.is_some()` and `!expanded_player` and `ime_bottom == 0`.
- **Geometry**: Full width, height `62.5dp` (`2.5dp` top progress bar + `60dp` content row `px: 12dp, py: 8dp`), top hairline border `1dp pal.border`.
- **Background**:
  - If `liquid_glass`: `.glass-bar` vertical sheen `rgba(255,255,255,0.12) -> 0.05`.
  - Else if `album_art_colors != false` & `art_pal.is_some()`: horizontal gradient `art.dark -> pal.primary`.
  - Else: `pal.primary`.
- **Top Progress Line**: `2.5dp` height spanning full width; track `pal.card`, progress fill `pal.highlight` (`width = w * (live_t / live_d)`).
- **Content Row** (`gap: 8dp` outer, `12dp` between cover and text):
  - **Artwork**: `44×44dp`, `CornerRadius::same(8)`, `object-cover`.
  - **Title + EQ + Artist** (`flex-1`, truncated):
    - Title: `15.5sp` SemiBold `pal.text_primary`; when `is_playing`, inline animated 3-bar EQ (`14dp` high, 3 bars `3dp` wide, `2.5dp` gap, `pal.highlight`).
    - Artist: `12sp` Regular `pal.text_secondary`.
  - **Buttons** (each `>=40–44dp` tap area):
    1. **Play / Pause**: `24dp` filled `Play` or `Pause` (or `24dp` rotating `Loader2` spinner when `is_resolving_stream && !is_playing`), `pal.text_primary`.
    2. **Next**: `24dp` filled `SkipForward`, `pal.text_primary`.
    3. **Close / Stop**: `20dp` `X`, `pal.text_secondary` (calls `stop_playback()`).
- **Touch Gestures on MiniPlayer**:
  - **Tap** artwork/title/artist → opens `NowPlayingScreen`.
  - **Swipe Up** (`dy <= -40dp`) → opens `NowPlayingScreen`.
  - **Swipe Left** (`dx <= -56dp && |dx| > |dy| * 1.2`) → `next_track()` + `haptic("click")`.
  - **Swipe Right** (`dx >= +56dp && |dx| > |dy| * 1.2`) → `previous_track()` + `haptic("click")`.
  - **Swipe Down** (`dy > 0`): live drag translation `translateY(dy)`, opacity `max(0.3, 1.0 - dy / 260.0)`; release with `dy > 90dp` → `stop_playback()`, else spring back to `0`.

---

## 3. Core Tab & Detail Views

### 3.1 Density Scaling (`settings.icon_size` & `settings.compact_view`)

| Element | Compact (`compact` / `compactView`) | Standard (`standard`) | Large (`large`) |
|---|---|---|---|
| Profile Avatar | `36×36dp` (`14sp` initial) | `44×44dp` (`18sp`) | `56×56dp` (`20sp`) |
| Quick Picks Cover | `48×48dp` (radius `8dp`) | `64×64dp` (radius `12dp`) | `80×80dp` (radius `16dp`) |
| Quick Picks Title / Artist | `12sp` / `11sp` | `15sp` / `13sp` | `17sp` / `15sp` |
| Shelf Card (`W × CoverH`) | `128dp × 144dp` (radius `8dp`) | `160dp × 176dp` (radius `12dp`) | `208dp × 224dp` (radius `16dp`) |
| Shelf Header | `18sp` Bold | `22–24sp` Bold | `28–30sp` ExtraBold |
| Quick Picks Header | `20sp` Bold | `28–30sp` Bold | `34–36sp` ExtraBold |
| Library Track Row Height / Art | `48dp` / `40×40dp` | `60dp` / `52–56dp` | `72dp` / `64×64dp` |

### 3.2 `HomeView` (`HomeView.tsx` + `ui.rs:3065`)

Vertical scroll container (`pb: 24dp` above MiniPlayer, horizontal screen padding `20dp`):
1. **Profile Header** (`pt: inset_top + 8dp`, `pb: 8dp`):
   - Circular avatar (`36/44/56dp`, `pal.card`, `1dp pal.border`, profile image or uppercase first initial) + Time-of-day greeting (`5..11` Good morning, `12..17` Good afternoon, `18..22` Good evening, else Late night listening) + `profileName` + `"Profile & settings"` subtitle. Tapping navigates to `Settings`.
   - Right-aligned **Resume Pill** (when `!is_playing && current_track.is_some()`): `▶ Resume: <title≤24chars>` accent pill; tap resumes playback.
   - Clickable `"OFFLINE"` status pill if `offline_only` is active.
2. **Quick Picks**:
   - Heading `"Quick Picks"` (`28-30sp` Bold). If >8 tracks, swipeable horizontal pager (`snap-x`, each page `92%` viewport width) OR page arrows `<` `>` in header.
   - Each page: **2 columns × 4 rows** (8 items per page), `gap: 12–16dp`. Each tile: rounded square cover (`48/64/80dp`) + truncated Title (`pal.highlight` if current) + truncated Artist + inline 3-bar EQ if playing. Tap starts `play_queue(quick_picks, idx)`; long-press opens `TrackOptionsSheet`.
   - Offline empty state: rounded-14 `pal.card` banner `"No offline songs available yet..."` + `"Go Online"` accent pill.
3. **Jump Back In** (PC parity — shown when `recent_collections` non-empty):
   - Heading `"Jump Back In"` + right `"History"` pill (opens Library → History tab).
   - Horizontal scroll of `146×146dp` rounded-14 cards with top-left dark kind pill (`ALBUM` / `PLAYLIST` / `ONLINE` / `MIX`), title (`13.5sp` Bold), subtitle (`11.5sp`).
4. **Followed Artists** (shown when `followed_artists` non-empty):
   - Horizontal scroll of `96×96dp` circular photos + centered artist name.
5. **Made for you** (`mt: 28dp`):
   - Daily Mixes (built from top artists + hits + similar radio), Discover Mix, Rediscover.
   - Horizontal scroll of shelf cards (`160×176dp` standard): **2×2 cover art collage**, bottom gradient scrim (`from-black/80 to-transparent`, `p: 8dp`) with white Bold `mix.title`, subtitle underneath (`mix.subtitle`), and top-right floating `32×32dp` circular button (`bg: black/60`, `ListPlus` → `Check` once saved as playlist).
6. **More like `<artist>`** (seeded from `currentTrack` or latest YT track in `recentlyPlayed`):
   - Horizontal scroll of shelf track cards (`160×176dp` image + top-left `20dp` `PlayCircle` + bottom-right live EQ badge in `black/65` pill when playing + title + artist).
7. **Your favorites**, **Your offline mixes**, & **Dynamic Home Feed Shelves** (Charts, Moods & Genres):
   - Optional uppercase `12sp` subtitle above `22–24sp` Bold section title + horizontal scroll of track shelf cards.
   - Infinite scroll sentinel at bottom loads +2 more feed rows (`"Discovering more music..."` spinner).

### 3.3 `SearchView` (`SearchView.tsx` + `ui.rs:4037`)

Vertical scroll container (`px: 20dp`):
1. **Header** (`pt: inset_top + 8dp`, `pb: 12dp`):
   - Back `ChevronLeft` (`28dp` icon, `44dp` tap target, clears active search query) + Title (`30sp` Bold: `"Search"` or `"Search results"` with `for "<query>"` `15sp` secondary subtitle).
2. **Search Pill Input** (`pb: 12dp`):
   - Full-width `rounded-full` (`CornerRadius::same(24)`), `height: 48dp`, `bg: pal.surface`, `1dp pal.border`, leading `Search` icon (`20dp`), placeholder `"Songs, artists, albums, playlists..."`, trailing Clear `X` button (or `Loader2` spinner when searching).
   - Focusing triggers `{"cmd":"show_ime","input_type":"search"}`; Enter / IME Search submits query, saves to `search_history` (max 10), hides IME.
   - **Autocomplete Dropdown**: Appears when typing & focused (`mt: 8dp`, `rounded-16`, `bg: pal.solid`, `1dp pal.border`, shadow): up to **3 history matches** (`History` icon) + up to **8 debounced (250ms) remote suggestions** (`Search` icon).
3. **Empty Query State** (when `submitted_query` is empty):
   - **RECENTLY OPENED** (`12–14sp` uppercase secondary): horizontal strip of `96×96dp` thumbnails (`rounded-12` for tracks, `rounded-full` for artists) + title + artist/Artist; long-press opens ContextSheet (`Play` / `Open artist`, `Remove from recently opened`).
   - **RECENT SEARCHES** header + `"Clear all"` button: vertical rows (`44dp` tall) with `Search` icon, query text, and right `X` remove button.
   - **TRENDING ARTISTS & GENRES**: wrapping pill chips (`rounded-full`, `px: 16dp, py: 8dp`, `bg: pal.surface`, `1dp pal.border`) for `["Drake", "Travis Scott", "Future", "King Von", "Lil Baby", "Kendrick Lamar", "Metro Boomin", "Hip Hop Hits"]`.
4. **Mode Chips** (shown when `submitted_query` non-empty, horizontal scroll, `gap: 8dp`, `pb: 14dp`):
   - **7 modes**: `Results` (`All`), `Your library`, `Songs`, `Artists`, `Albums`, `Videos`, `Community Playlists`.
   - Chip style: `px: 18dp, py: 9dp`, `rounded-8`, `15sp` SemiBold; active = `pal.highlight` fill + `pal.text_inverse` text; inactive = `pal.card` fill + `pal.text_primary` text.
5. **Mode Layouts**:
   - **Results (`All`)**: Sections with `"View all"` right link: *In your library* (2 playlists + 3 songs with `Download`/`Heart` micro-icons), *Artists* (3 rows, `72–80dp` circular avatar + `18sp` name + `15sp` subtitle), *Songs* (5 rows, `56dp` rounded-8 cover + title + clickable `"Song, <artist>"` + live EQ + `⋮` options), *Playlists* (`144×144dp` horizontal strip), *Albums* (`144×144dp` horizontal strip).
   - **Your library**: Full offline matches across liked, downloads, history, local tracks, and playlists.
   - **Songs / Videos**: Full vertical `SongRow` list with infinite scroll / `"Load more"` pagination (`Loading more songs...` / `No more results`).
   - **Artists**: Full vertical `ArtistRow` list (`80dp` circular thumbnail).
   - **Albums**: **2-column grid** (`gap-x: 16dp, gap-y: 20dp`), 1:1 rounded-12 cover + `15sp` title + `13sp` artist.
   - **Community Playlists**: Vertical list (`80×80dp` rounded-12 cover + title + `author • songCount` + right action button `Add` / `Adding...` / `Added` [accent] / `Retry` [red tint]) + infinite scroll / `"Load more playlists"` pagination (`search_community_playlists_page`).
   - Tapping any Artist / Album / Community Playlist / Local Playlist pushes `ArtistDetailView` or `PlaylistDetailView` inside the tab.

### 3.4 `LibraryView` (`LibraryView.tsx` + `ui.rs:5286`)

Vertical scroll container (`pb: 24dp`):
1. **Header** (`pt: inset_top + 8dp`, `px: 20dp`, `pb: 8dp`):
   - Left: `"Library"` (`30sp` Bold).
   - Right action buttons (`gap: 8dp`):
     - `ClipboardPaste` / `Upload` (`44dp` circle `pal.card`) → `ImportPlaylistSheet`
     - `FolderPlus` (`44dp` circle `pal.card`) → `pick_audio_files` (opens `ImportSongsSheet`)
     - `+ Folder` pill or `FolderSearch` (`44dp` circle) → `pick_audio_folder` / `scan_device_audio`
     - `Plus` (`44dp` circle `pal.card`) → Create New Playlist dialog
2. **Library Overview Summary Strip** (`px: 20dp, pb: 10dp`, PC parity):
   - Single-line `12sp` `pal.text_secondary`: `{N} songs · {M} playlists · {K} liked · {D} offline ({size}) · {L} local · {total_dur}` (omit zero optional segments).
3. **6 Horizontal Scrollable Tabs** (`px: 20dp`, bottom `1dp pal.border`):
   - `Songs`, `Playlists` (default tab unless incoming audio files requested `Songs`), `Albums`, `Artists`, `History` (PC parity), `Discover`.
   - Active tab: `pal.text_primary` SemiBold + `2dp` bottom underline in `pal.highlight`. Inactive: `pal.text_secondary`.
4. **Meta & Filter Row** (`px: 20dp, py: 10dp`):
   - Left: `{count} items` (`13-14sp`) + `ArrowDownAZ` sort toggle (cycles `Default` / `Title A-Z` / `Artist A-Z` / `Length` / `Plays` on Songs, or A-Z toggle elsewhere).
   - Right: inline `"Filter library..."` compact input (non-Discover tabs) + `Download` shortcut (opens `DownloadsView`) + `Search` shortcut (switches to Search tab).
5. **Tab Contents**:
   - **Playlists**:
     - Top **2-column square grid** (`gap-x: 20dp, gap-y: 24dp`, `px: 20dp`) of 4 built-in cards (`aspect-square`, `CornerRadius::same(16)`, `bg: pal.card`, centered `56–64dp` icon + title `15sp` SemiBold + count subtitle):
       1. `Recently Played` (`History` icon)
       2. `Favorites` (`Heart` filled in `pal.highlight`)
       3. `Cached/Offline` (`Plane` icon + `{N} offline ({MB})`)
       4. `Downloads` (`Download` icon)
     - Below (`mt: 28dp`): `"YOUR PLAYLISTS"` header + **2-column square grid** of user playlists (pinned playlists floated first with top-left dark `"★ Pin"` badge). Cover = custom `coverUrl` or first track cover (or `2×2` collage when ≥4 tracks, or `Disc3` fallback). Tap opens `PlaylistDetailView`; **long-press** opens `PlaylistMenuSheet`.
   - **Songs**: Action header (`Play All` `36dp` accent circle, `Shuffle`, sort pills `Added / Title / Artist / Length / Plays`) + track rows (`48/60/72dp` height per density setting) with cover, title, artist, duration, play count `×N` (when `showPlayCounts`), **`Local` pill** (for local files), **`✓` offline icon**, and `⋮` options.
   - **Albums**: **2-column square grid** (`rounded-16`, album cover + title + `artist · N songs`).
   - **Artists**: **2-column centered grid**: `128×128dp` circular cover + top-right `28dp` circular `X` hide button (`bg: pal.card`, `1dp pal.border`, restores in Settings > Content) + name + `N songs`.
   - **History** (PC parity): `"Play History Timeline"` + `"Clear History"` pill; chronological sections grouped in local calendar time: **`Today`** (`Just now · HH:MM`, `Xm ago · HH:MM`, `Xh ago · HH:MM`), **`Yesterday`** (`HH:MM`), **`Earlier`** (`Mon D · HH:MM`) with `7dp` accent dot + section count + `52dp` track rows with right timestamp pill.
   - **Discover**: Genre quick-search chips (`top hits`, `new music`, `hip hop`, `pop`, `lofi`, `r&b`) + auto-loaded infinite song feed (`"Load more songs"` / scroll sentinel). Shows `"Go Online"` card when Offline Mode is active.
6. **Footer Count Hint**: `px: 20dp, pt: 24dp`, `12sp` `pal.text_secondary`: `{downloads} songs saved offline • {favorites} favorites`.

### 3.5 `PlaylistDetailView` & `PlaylistHero` (`PlaylistDetailView.tsx`, `PlaylistHero.tsx`, `ui.rs:6129`)

- **Hero Variant A — `PlaylistHero`** (used by `LikedMusicView` and `DownloadsView`):
  - Height `240–272dp` (`208dp` compact) + `inset_top`.
  - Signature multi-stop gradient: diagonal base `#6a3cc4` (top-left) / `#b0309a` (top-right) / `#d6336c` (55%) → `#000000` (100%), radial glow at `(85%, 70%)` `#e4505a`, bottom `64dp` fade to `#000000`.
  - Centered beamed eighth-note white vector silhouette (`120–144dp`, white @ 95% with drop shadow).
  - Top-left floating circular Back button (`40dp`, `bg: black/45`).
- **Hero Variant B — Cover Hero** (used by Custom Playlists, Albums, Recently Played, Mixes, Community Playlists):
  - Height `260–310dp` + `inset_top`: blurred `1.25×` playlist cover (or vertical album-art tint gradient `blend(art.dark, art.rgb, 0.20) -> pal.primary`) + dark gradient scrim (`black/20 -> black/40 -> black`).
  - Top bar (`top: inset_top + 10dp`, `px: 16dp`): Left `44dp` circular Back button; Right cluster (`gap: 8dp`): `Edit3` Rename (custom playlists), `Trash2` Delete (custom playlists), `MoreVertical` Playlist Options (or `+ Save Playlist` pill on Mixes/Community Playlists, or `Clear History` pill on Recently Played).
  - Centered **`144×144dp` rounded-16 artwork card** (`border: 1dp white/10`, deep drop shadow; on custom playlists tapping opens image picker to change playlist cover).
- **5-Button Playback Action Bar** (`px: 20dp, pt: 8dp`, spaced evenly):
  1. `48×48dp` accent circle `Play All` (`pal.highlight`, `pal.text_inverse` filled play icon)
  2. `Shuffle` (`44dp` hit target, `24dp` icon, `pal.highlight` when active)
  3. `ListPlus` Queue Playlist (`24dp`)
  4. `Check` Save All to Library (`24dp`, `pal.highlight` when all saved)
  5. `Share2` Share Playlist (`FRFPL1:` code copy + Android Share sheet)
- **Title & Subtitle** (`px: 20dp, pt: 12dp`):
  - Title `30sp` ExtraBold (or inline rename input when renaming), uppercase subtitle `13sp` SemiBold `pal.text_secondary`, optional editable playlist description.
- **Utility & Sort Bar** (`px: 20dp, py: 12dp`, bottom `1dp white/10`):
  - Left: `{N} 🎵`, 5-way Sort pill (`Default` / `Title A–Z` / `Artist A–Z` / `Shortest` / `Longest`), `⏱ {total_dur}`, **Collection Offline Readiness** badge (`· All offline ✓ (12.4 MB)` in `pal.highlight` or `· 4/12 offline (12.4 MB)` in `pal.text_secondary`), `Select` multi-select toggle.
  - Right: `Download` / `✓ Already downloaded` (emerald `#34d399` or accent), `Search` toggle (reveals inline filter bar), `CSV Export` / `⋮` Options.
- **Multi-Select Batch Bar** (when `Select` active): `pal.card` with accent border showing `{N} selected`, `Select All`, `Clear`, `Queue (N)`, `+ Playlist`, `Download`, `Remove`.
- **Track Rows**:
  - `48×48dp` rounded-8 cover, title (`15sp` SemiBold, `pal.highlight` if current), artist (`12.5sp`), live EQ when playing, monospace duration (`12sp`), `Local` / `Smart` pill badge, offline check/size, quick trash (custom playlists), `⋮` Options.
  - **Custom Playlist Reordering**: Left `⋮⋮` drag grip (`paint_drag_grip`, 2×3 dots) supports touch drag-and-drop with glowing accent insertion line + floating translucent preview badge (plus `↑`/`↓` accessibility controls).
- **Suggested Songs Section** (bottom of custom/community playlists, `border-t 1dp white/10`):
  - Header `"SUGGESTED SONGS"` + `"Recommended tracks matching this playlist"` + `"Refresh"` pill with spinning `RefreshCw`.
  - Up to 10 cards (`44dp` cover, title, artist, reason line e.g. `More from <artist>` / `Like "<song>"`, `⋮` button, `+ Add` accent pill → `✓ Added`).

### 3.6 `ArtistDetailView` (`ArtistDetailView.tsx` + `ui.rs:4828`)

1. **Sticky Collapsing Header**: Transparent over photo; fades to `rgba(10,10,10, clamp((scrollY-140)/120, 0, 0.92))` with `inset_top` padding, circular `44dp` Back button, and artist name fading in after `scrollY > 200`.
2. **Parallax Hero Banner** (`height: 320dp`): Artist photo (`object-cover`, top-25% focal point, parallax `translateY(scrollY * 0.35)`, scale `1 + min(scrollY,300)/1500`, opacity `max(0.15, 1 - scrollY/380)`) + gradient to `pal.primary` + bottom-left `36sp` Black artist name + `{N} songs • {M} liked`.
3. **Action Row** (`px: 20dp, py: 12dp`): `48dp` accent circle `Play All`, `44dp` `Shuffle`, `Follow` / `Following` pill toggle.
4. **About Section** (when bio or audience stats exist): `"About"` (`20sp` Bold), stats line (`monthlyAudience • subscribers • views`), 4-line clamped bio with `"Show more"` / `"Show less"` toggle and `"From Wikipedia"` external link.
5. **Liked Songs by `<artist>`** (if any): Heart icon header + track rows with inline Heart toggle + duration + `⋮`.
6. **Most Popular**: Top 5 tracks (`56dp` cover rows) + `"Show all {N}"` / `"Show less"` toggle.
7. **Videos**: Horizontal scroll of `224×128dp` (16:9) rounded-12 video thumbnails with centered `40dp` `black/60` play circle + title + artist.
8. **Albums** & **Singles & EPs** (fallback: local **Records**): Horizontal scroll of `144×144dp` rounded-12 cards (Albums has `"Show all {N}"` toggling to 2-column grid); tapping opens `PlaylistDetailView` for that release.
9. **All Songs**: Full track list + infinite scroll / `"Load more songs"` pill button.

### 3.7 `DownloadsView`, `LikedMusicView` & `PlaylistsView`

- **`DownloadsView`**:
  - `PlaylistHero` (`title: "Downloads"`, `subtitle: "playlist"`).
  - **Offline Mode & Smart Controls Row**: Offline Mode quick toggle + `"Clear Smart Downloads ({N})"` pill (removes only smart-owned tracks, preserving manual downloads).
  - **Active Downloads Cards**: `rounded-16`, `bg: pal.surface`, `1dp pal.border`, `44dp` cover, title, `4dp` progress track (`pal.card` / `pal.highlight`, red `#ef4444` on fail), right percentage (`...` / `45%` / `✓` / `✕`), status subtext (`Finding audio stream...` / `Downloading 45%` / `Saved offline` / `Download failed`), Cancel trash icon.
  - **Download Queue Section**: Header `DOWNLOAD QUEUE · N` + `Retry failed`, `Pause`/`Resume`, `Clear` actions + optional red error/pause-reason banner + queued/retrying (`Retrying (1/3) in 12s`) / failed cards with `Retry` pill & remove trash.
  - **Downloaded Tracks List**: `48dp` cover rows, **`Auto` / `Smart` badge** (`px: 6dp, py: 2dp`, accent tint) for smart-owned downloads, duration + file size (`4.3 MB`), trash button (`remove_download`), `⋮` options.
  - **Empty State**: Dashed `2dp pal.border` rounded-24 card with `64dp` Download icon box + `"NO DOWNLOADED SONGS"` + helper copy.
- **`LikedMusicView`**:
  - `PlaylistHero` (`title: "Liked Music"`, `subtitle: "playlist"`).
  - Track rows (`48dp` cover) with inline filled `pal.highlight` Heart button (tap unlikes), duration, `⋮` options. Empty dashed card `"NO LIKED SONGS YET"`.
- **`PlaylistsView`** (Playlist Manager layout / collage reference):
  - `PlaylistCollageIcon`: `>=4` tracks → `2×2` grid with `2dp` gap; `1..3` tracks → single cover with `black/20` scrim; `0` tracks → `pal.surface` box with centered `Disc` icon.
  - Supports Create Playlist & Rename Playlist modals (Title + optional Description).

---

## 4. `NowPlayingScreen` — Mobile Vertical Full-Screen Layout

Full-screen overlay (`z-40`, `bg: pal.primary` + album-art multi-stop backdrop + blurred cover glow + dark scrim). Opens on Artwork mode by default.

### 4.1 Drag-Down Handle & Minimize Gesture (`ui.rs:10485-10579`)

- **Top Centered Pill**: `46×4.5dp`, `CornerRadius::same(3)`, positioned at `inset_top + 8dp`, white alpha `95` idle → `185` dragging → `240` once `drag_y >= 85dp`.
- **Gesture**: Vertical drag down on handle or non-interactive backdrop shifts the entire player down by `drag_y.clamp(0, screen_h * 0.75)`.
- **Dismiss Threshold**: Release with `drag_y >= 85dp` **OR** flick `(drag_y >= 22dp && velocity_y >= 380dp/s)` minimizes to `MiniPlayer`; otherwise springs back (`drag_y *= 0.72` per frame).
- While `drag_y >= 85dp`, render `"Release to minimize"` (`11sp` `pal.text_secondary`) beneath the pill.

### 4.2 Top Bar Controls (`pt: inset_top + 18dp`, `px: 16dp`)

- **Left**: `ChevronDown` minimize (`44dp` target, `28dp` icon).
- **Center Action Strip**:
  - `Cast` (`20dp`, `pal.highlight` glow while casting) → `CastSheet`
  - `ListPlus` (`20dp`) → `AddToPlaylistSheet`
  - `Sliders` (`20dp`, `pal.highlight` if EQ active) → `EqualizerSheet`
  - `List` Queue toggle (`20dp`, `pal.highlight` if Queue tab/sheet open)
  - `MoreVertical` (`20dp`) → `TrackOptionsSheet`
- **Right**: `X` Stop & Close (`44dp` target, `24dp` icon, red hover/press).
- **Sleep Timer Pill** (when active, centered under action strip): `⏱ mm:ss ×` or `⏱ Ends after this song ×` (`11sp`, `bg: pal.card@70%`, rounded-full; tap cancels sleep timer).

### 4.3 View Mode Indicator & Center Panel Switcher

- **Horizontal Tab Pills + Mode Dots**:
  - Primary swipeable dots (`6dp` height: active `24dp` pill in `pal.highlight`, inactive `6dp` dot in `white/20`) AND compact horizontal tab bar: **`Artwork`**, **`Lyrics`**, **`Up Next (N)`**, **`Related`**, **`Track Info`**.
  - **Horizontal Swipe Gesture**: `|dx| > 45dp && |dx| > |dy| * 1.1` cycles between `Artwork ↔ Lyrics ↔ Up Next ↔ Related ↔ Track Info`.

### 4.4 Center Stage — Artwork Mode

1. **Artwork Style Toggle** (top-right corner button or bottom tool strip): toggles between **Spinning Vinyl** and **Square Cover Art**:
   - **Spinning Vinyl** (`covers.rs:1563`):
     - Radius `vr = min(avail_w * 0.36, avail_h * 0.38, 152dp)`.
     - **5-layer radial ambient halo**: radii `[1.30, 1.22, 1.15, 1.08, 1.03] * vr`, alpha multipliers `[0.14, 0.24, 0.40, 0.65, 0.85]` × pulsing `halo_alpha` (`52 + 26*|sin(2.2t)|` playing, `16` paused) in `art.accent`.
     - **64-segment circular textured mesh** rotating continuously while playing (`~20s/rev` = `0.314 rad/s`).
     - Outer `4dp` stroke in `pal.card`; centered spindle cutout `r = clamp(vr * 0.145, 14..20dp)` filled `pal.primary` with `2dp` `pal.card` stroke.
   - **Square Cover Art**:
     - Size `min(320dp, avail_w - 48dp, avail_h - 56dp)` 1:1 square, `CornerRadius::same(16–22)`, `1dp` inner ring `white/10`, ambient shadow `art.accent @ 33%`.
     - Playing: subtle slow zoom/drift (`scale 1.02..1.08`); Paused: `scale 0.95`, `opacity 0.90`.
2. **Double-Tap Heart Burst**:
   - Two taps within `<300ms` on artwork likes/toggles favorite, triggers `haptic("click")`, and paints an expanding/fading filled `pal.highlight` heart centered on artwork over `0.85s` (`size: 54dp -> 86dp`, `alpha: 245 -> 0`).
3. **Audio Visualizer** (`AudioVisualizer.tsx` + `effects.rs:506-604`, active while `is_playing`):
   - `ring`: **72 mirrored radiating rounded bars** starting at `vr + 4.5dp`, length `4dp + v * clamp(vr * 0.30, 16..44dp)`, `5.4dp` soft glow (`v > 0.15`) + `2.6dp` core + rounded cap tip.
   - `bars`: Strip (`height: 40–44dp`, `mt: 10dp`) of **32 center-mirrored rounded pill bars** (bass in middle, highs outward, `3dp` gap, glow halo when `v > 0.12`).
   - `wave`: Strip (`height: 40–44dp`, `mt: 10dp`) of **63-point edge-tapered waveform** drawn in 3 passes (`7dp @ alpha 42`, `3.8dp @ alpha 115`, `2dp @ alpha 245`).
   - `off`: Hidden.

### 4.5 Track Info, Micro-Chips & Next Up Peek (`ui.rs:9429-9677`)

- **Title & Artist Row** (`px: 24dp, pt: 12dp`):
  - Left: Track Title (`20sp` if `len > 30` else `24sp`, Bold, 2-line clamp; tap toggles full multi-line wrap), clickable Artist (`16sp` `pal.text_secondary` → closes player & opens `ArtistDetailView`), optional `CastingLabel` (`Cast` icon + `"Playing on <TV>"`).
  - Right: Favorite Heart button (`44dp` tap area, `28dp` icon, `pal.highlight` filled when liked with pop animation).
- **Audio Quality / Source & Active Modifier Micro-Chips** (`px: 24dp, pt: 6dp`, horizontal wrap, `gap: 5dp`, each chip height `22dp`, `10.5sp`, `CornerRadius::same(11)`):
  - **Codec/Bitrate Badge** (e.g. `OPUS 160k`, `AAC 128k`, `FLAC 24/96`; accent highlight for lossless `FLAC`/`ALAC`/`WAV`; tap → Song Details).
  - **Source Badge**: `LOCAL` / `OFFLINE` (accent active) or `STREAM` (neutral); tap → Song Details.
  - **Play Count**: `×N` (when `show_play_counts && N > 0`).
  - **Playback Speed**: e.g. `1.25×` (shown when `|speed - 1.0| > 0.02`, accent active; tap resets to `1.0×` + toast).
  - **Active EQ**: `EQ: <Preset>` (shown when EQ enabled & non-flat; tap opens `EqualizerSheet`).
  - **Mono / Balance**: `MONO` or `BAL L25%` / `BAL R25%` (shown when non-center; tap opens `EqualizerSheet`).
  - **Crossfade**: `XF 5s` (shown when `crossfade >= 0.5s`).
  - **Sleep Timer**: `⏱ 14:52 ×` (tap cancels).
  - **A-B Loop**: `Loop A 0:42 ×` or `A-B 0:42–1:15 ×` (tap clears).
- **Next Up Peek Strip** (`px: 24dp, mt: 8dp`, hidden when Queue tab is open):
  - Full-width `30dp` height rounded-8 card (`bg: pal.card@60%`, `1dp pal.border`): left `"NEXT"` (`9.5sp` Bold `pal.highlight`), middle truncated `"<title> — <artist>"` (`12sp` `pal.text_secondary`), right `SkipForward` (`12dp`). Tap skips to next track immediately.

### 4.6 Seekbar, Scrub Preview, A-B Loop & Bookmarks (`ui.rs:9777-9917`)

- **Touch Area**: Full width (`px: 24dp`), `height: 36dp` (visual `4dp` centered track in `white/15`, fill in `pal.highlight`, `12dp` glowing thumb circle when dragging/scrubbing).
- **A-B Section Loop Overlay**:
  - Color `#FACC15` (`rgb(250, 204, 21)`).
  - When A is set: `12dp` vertical `2dp` tick at `ax`.
  - When A & B are set: `6dp`-tall filled range bar `ax..bx` at alpha `175` + `12dp` vertical ticks at both ends.
- **Cyan Bookmark Pins**:
  - Color `#38BDF8` (`rgb(56, 189, 248)`).
  - For each track bookmark: `11dp` vertical `2dp` pin + `2.5dp` radius dot at top. Tapping a pin jumps playback to `bm.time_sec`.
- **Scrub Timestamp Preview Pill**:
  - While dragging/scrubbing the seekbar, render a floating tooltip pill centered `6dp` above the track at touch X (clamped within track bounds):
  - `bg: with_alpha(pal.surface, 242)`, `1dp stroke with_alpha(pal.highlight, 150)`, `CornerRadius::same(6)`, `height: 22dp`, `11sp` monospace `pal.text_primary`.
  - Text: `m:ss`, or `m:ss · <Bookmark Label>` when touch X is within `10dp` of a bookmark pin.
- **Timestamps Row** (`mt: 2dp`):
  - Left: elapsed time `m:ss` (`12sp` monospace `pal.text_secondary`).
  - Right: total `m:ss` OR remaining `-m:ss` (`12sp` monospace, `44×28dp` clickable target toggling `show_remaining_time`).

### 4.7 Transport Bar & Bottom Action Strip

- **Main 5-Button Transport Row** (`px: 24dp, pt: 10dp`, evenly spaced):
  1. `Repeat` (`off` secondary, `all` accent/card pill, `one` `Repeat1` icon in accent/card pill, `44dp` target, `24dp` icon).
  2. `SkipBack` (`48dp` target, `30dp` filled icon, `pal.text_primary`).
  3. **Play / Pause Primary Circle**: `64×64dp` circle, `bg: pal.highlight`, `fg: pal.text_inverse`, `30dp` filled `Play` (+2dp X optical shift) / `Pause` (or `Loader2` spinner when resolving), `playBounce` scale animation on tap + `haptic("click")`.
  4. `SkipForward` (`48dp` target, `30dp` filled icon, `pal.text_primary`).
  5. `Shuffle` (`44dp` target, `24dp` icon, active card pill when on).
- **Secondary Bottom Tool Strip** (`px: 24dp, pt: 10dp, pb: inset_bottom + 8dp`, horizontally scrollable pill strip):
  - `Vinyl / Cover` toggle, `Vis: Off/Ring/Bars/Wave` cycle pill, `Speed (1.0×)` cycle pill (`0.5 / 0.75 / 1.0 / 1.25 / 1.5 / 2.0`), `A-B` loop cycle pill (tap: set A → set B → clear; long-press: clear), `+ Mark` drop bookmark pill, `Sleep Timer` quick pill, `Download` / `✓`, `Radio` (YT tracks), Volume mute + compact slider row (`Mute` icon + slider + `XX%` monospace).
  - If track has bookmarks: wrapping row of `Markers:` chips (`0:42 ×` — tap seeks, long-press deletes).

### 4.8 Sub-Tabs inside `NowPlayingScreen` (`Lyrics`, `Up Next`, `Related`, `Track Info`)

- **Lyrics**: Embeds `LyricsPanel` (§5.1).
- **Up Next (Queue)**:
  - Header: `UP NEXT · {pos}/{total} · {remaining} left` + 4 compact icon buttons (`Search` filter toggle, `ListPlus` Save queue as playlist inline form, `Shuffle` queue, `Trash` clear queue).
  - Scrollable queue list (`56dp` rows, `44dp` cover, current row tinted `pal.highlight@22`, live EQ bars, `⋮⋮` drag-and-drop reorder handle + `↑`/`↓` + `X` remove). Tap jumps to index.
- **Related**:
  - Header `SIMILAR TO <ARTIST>` + `Start Radio` & `Play All` pills + scrollable track rows (for local-only tracks, shows info message).
- **Track Info**:
  - Rounded-14 `pal.surface` card (`1dp pal.border`, `p: 16dp`) with key-value rows: `Title`, `Artist`, `Album`, `Genre`, `Duration`, `Audio Format` (codec/bitrate/sample rate/channels), `Stream Source`, `Output Rate`, `Plays`, `Availability` (`Saved locally (X MB)` / `Local file (X MB)` / `Streamed`), truncated `Path`.
  - Bottom action pills: `Share Song`, `Copy Track Link` (YT tracks), `Copy ID`.

---

## 5. `LyricsPanel` & `LyricsFullscreen`

### 5.1 Embedded `LyricsPanel` (`LyricsPanel.tsx` + `ui.rs:9959-10250`)

- **Timing Engine**:
  - Internal 100ms clock carry-forward between backend ticks (clamped `<= 1.5s`, ignores backward jitter `< 0.7s`).
  - `lyric_time = live_t - lyric_offset + 0.15` (150ms visual lead).
  - `word_time = live_t - lyric_offset + 0.05` (50ms visual lead).
  - Per-track `lyric_offset` persisted in `±0.5s` increments (positive = show lyrics later).
- **Karaoke Sweep Math (`lyricsSync.ts`)**:
  - **Word-by-word (`<mm:ss.xx>` enhanced LRC)**: `word_progress = clamp((word_time - w.time) / max(0.05, word_end - w.time), 0..1)`. `>= 0.98` renders in `pal.highlight`; `<= 0.02` in `with_alpha(pal.text_primary, 115)`; partial word splits at character boundary `round(chars * prog)` with sung prefix in `pal.highlight` and remainder blended `blend(unsung, sung, prog * 0.45)`.
  - **Line-timed LRC**: `pace = max(1.2, word_count * 0.3 + 0.6)`, `fill = clamp((lyric_time + 0.25 - line.time) / max(0.4, min(gap * 0.9, pace)), 0..1)`. Sweeps `pal.highlight` across characters left-to-right over unsung `with_alpha(pal.text_primary, 115)`.
- **Toolbar** (wrapping compact pills above scroll area):
  - Status label: `WORD-BY-WORD LYRICS` / `SYNCED LYRICS` / `LYRICS`
  - `Fullscreen` (`Maximize2`) → opens `LyricsFullscreen`
  - `Follow` (`LocateFixed`, inverted colors `bg: text_primary, fg: bg_primary` when active)
  - Timing nudge pill: `−` (`-0.5s`) | `Timing` / `+0.5s` | `+` (`+0.5s`)
  - Text size: `A-` / `A+` (`scale` `0.75..1.5`, step `0.1`)
  - `Copy` (copies plain stripped lyrics, shows `Copied ✓` for 2s)
  - `Share` → opens `LyricCardSheet` around active line
  - `Edit` (`LyricsManagerSheet`) & `Refresh` (re-fetch)
- **Scrolling & Interactions**:
  - Center-aligned in embedded panel (`active: 20–24sp * scale` ExtraBold; past `16sp` alpha `50%`; upcoming `16sp` alpha `40%`).
  - **Tap any synced line**: `seek_to(max(0, line.time + offset))` and immediately resume `Follow`.
  - **Long-press any line**: opens `LyricCardSheet` centered on that line (with 1 line before + 1–2 lines after).
  - **Manual Scroll Auto-Pause**: Any touch scroll pauses `Follow` for **6.0 seconds** and floats sticky `"Back to current line"` pill (`bg: text_primary, fg: bg_primary`) at bottom of scroller.
  - **Empty State**: `"No lyrics found for this song"` + `"Search / Paste Custom Lyrics"` pill button → `LyricsManagerSheet`.

### 5.2 `LyricsFullscreen` Mobile Portrait Mode (`LyricsFullscreen.tsx` + `ui_modals.rs:426`)

- **System Signals**: Sends `{"cmd":"keep_screen_on","enabled":true}` while open and `false` on close. Back button exits fullscreen.
- **Backdrop**: Blurred album cover (`scale 1.25`, `opacity 0.40`) + vertical `art.dark -> pal.primary` gradient + 2 ambient glow circles + dark scrim (`black@75 -> black@155`).
- **Drag-Down to Close**: Top centered drag pill (`46×4.5dp`); drag down `>= 85dp` (or flick) closes fullscreen.
- **Top Chrome** (hidden when `controls_hidden == true`):
  - `pt: inset_top + 12dp`, `px: 20dp`: Left `52×52dp` rounded-8 cover + truncated Title (`17sp` ExtraBold white) & Artist (`13sp` white@75%).
  - Top-right circular `40dp` buttons (`bg: black/45`): `EyeOff` (Hide Controls) + `Minimize2` (Close).
- **Controls Strip** (hidden when `controls_hidden`):
  - Text scale pill (`−` / `100%` / `+`, `0.4..1.8` step `0.1`; also supports 2-finger pinch zoom), `Follow`, `-0.5s / Timing / +0.5s`, `Copy`, `Share`, `Edit`.
- **Lyrics Scroll Area**:
  - Left-aligned large karaoke lines (`active: 30sp * scale` ExtraBold, `inactive: 24sp * scale` Bold, line gap `16dp * scale`, top/bottom vertical padding `~25%` viewport height so first/last lines center smoothly, vertical fade scrim at top/bottom 16%).
  - **Tap on empty lyrics area / toggle**: hides or restores all controls. When hidden, show 3s floating pill `"Tap anywhere to show controls"`.
  - Tap line → seek; long-press line → `LyricCardSheet`.
- **Bottom Transport Bar** (hidden when `controls_hidden`, `pb: inset_bottom + 12dp`, `px: 20dp`):
  - Compact seek slider + `m:ss / m:ss` timestamps.
  - Centered row (`gap: 32dp`): `SkipBack` (`26dp`), `48dp` accent circle `Play`/`Pause` (`22dp`), `SkipForward` (`26dp`).

---

## 6. `SettingsView` Hierarchy & ALL Modals / Bottom Sheets

### 6.1 `SettingsView` Mobile Drill-Down Hierarchy (`SettingsView.tsx` + `ui.rs:7421`)

- **Main Menu Screen**:
  - Header: `"Settings"` (`30sp` Bold, `pt: inset_top + 8dp`, `px: 20dp`).
  - **Profile Card** (`mx: 20dp, mb: 16dp`, `rounded-16`, `bg: pal.surface`, `p: 16dp`): `56×56dp` circular avatar + `18sp` Bold `profileName` + `"Profile, theme and colours"` + right chevron → opens `Personalisation`.
  - **8-Section Grouped Card** (`mx: 20dp`, `rounded-16`, `bg: pal.surface`, `1dp pal.border` dividers between rows, each row `min-height: 60dp`):
    1. `Language` (`Languages` icon, hint: current native language name)
    2. `Personalisation` (`Palette`, hint: `"Theme, colours, album art, background"`)
    3. `Content` (`LibraryBig`, hint: `"Sorting and what you see"`)
    4. `Music & Playback` (`Music`, hint: `"Crossfade, equalizer, alarm, sync, stats"`)
    5. `Download` (`Download`, hint: `"Quality, auto and smart downloads"`)
    6. `Backup & Restore` (`History`, hint: `"Keep your library safe"`)
    7. `Misc` (`Settings2`, hint: `"Alarm, stats, widget & touch tips"`)
    8. `App Info` (`Info`, hint: `"Version and build"`)
- **Section Sub-Page** (slides in on tap; Android Back pops to main menu):
  - Sticky header (`bg: pal.primary@95%`, `pt: inset_top + 4dp`, `pb: 12dp`): `44dp` circular `ChevronLeft` back button + `24sp` Bold section title.
  - All controls wrapped in `rounded-16 bg: pal.surface` container (`mx: 16dp, p: 16dp`).
  - **Switch Component**: `48×28dp` pill track (`pal.highlight` ON, `pal.card` + `1dp pal.border` OFF), `20dp` circular knob (`pal.text_inverse` ON right, `pal.highlight` OFF left).

### 6.2 Exhaustive Settings Inventory (Every Section & Control)

1. **Language (`14` exact languages)**:
   `en` English, `es` Español (Spanish), `pt` Português (Portuguese), `fr` Français (French), `de` Deutsch (German), `it` Italiano (Italian), `nl` Nederlands (Dutch), `tr` Türkçe (Turkish), `ru` Русский (Russian), `hi` हिन्दी (Hindi), `id` Bahasa Indonesia (Indonesian), `ja` 日本語 (Japanese), `ko` 한국어 (Korean), `zh` 中文（简体） (Chinese Simplified). Footnote: `"Song titles, artists and lyrics stay in their own language."`
2. **Personalisation**:
   - **THEME**: Vertical list of all 12 built-in themes (color dot + label + `Check` mark).
   - **BACKGROUND ANIMATION**: Chip group (`Off`, `Meteor Shower`, `Cosmic Dust`, `Matrix Rain`, `Rain Drops`, `Aurora Waves`, `Gradient Flow`, `Floating Orbs`, `Starfield`).
   - **FONT STYLE**: Chip group (`Sans`, `Mono`, `Serif`, `Rounded`, `Display`).
   - **ICON & LIST SIZE**: Chip group (`Compact (Small Icons)`, `Standard`, `Large`) + `Compact track lists` toggle switch.
   - **PROFILE**: Tappable `64dp` circular avatar (`pick_image("profile_avatar")` + `Reset` if set) + `Your name` text input.
   - **ALBUM ART**: Switches for `Colors from album art` (default ON), `Album art as accent` (default OFF), `Liquid Glass` (default OFF), plus `Visualizer style` chip/selector (`Off`, `Ring around the cover`, `Glowing bars`, `Smooth wave`).
   - **CUSTOM COLORS**: `Use custom colors` switch → reveals Accent hex input + 6 preset swatches (`#8b5cf6`, `#38bdf8`, `#fb7185`, `#34d399`, `#fbbf24`, `#ffffff`) + Background hex input.
   - **BACKGROUND & TRANSPARENCY**: `Background image / GIF` (`Upload` via `pick_image("wallpaper")` + `Remove` if set) + `Overlay transparency • X%` slider (`0%..90%`, step `5%`).
3. **Content**:
   - **DEFAULT LIBRARY SORTING**: Chips (`Title`, `Artist`, `Date Added`).
   - **LIBRARY ICON & LIST SIZE**: Chips (`Small Icons (40px)`, `Standard Icons (56px)`, `Large Icons (64px)`).
   - **Show play counts** switch (displays `×N` badges on track rows & Now Playing).
   - **Engines Status**: `YouTube Music engine` (`CONNECTED` badge), `Invidious mirrors` (`CONNECTED` badge).
   - **YouTube Data API key**: Password-masked optional input (`"Optional: verifies alternate uploads are embeddable..."`).
   - **Hidden artists** (shown if `> 0`): count + `Restore` button.
   - **Clear listening history** action button.
4. **Music & Playback**:
   - Switches: `Auto-play next`, `Normalize volume / loudness`, `Gapless Playback` (when crossfade is Off), `Preserve Vocal Pitch` (WSOLA time-stretch vs vinyl pitch-shift), `Mono Audio`.
   - Sliders: `Crossfade • Off / 1–12 s` (`0..12` step `1`), `Stereo Balance` (`-1.0 L .. 0.0 Center .. +1.0 R`, step `0.05` + `Center` reset button).
   - **Tool Cards** (`64dp` rounded-16 `pal.card` with `38dp` icon tile):
     - `Alarm` (shows next scheduled alarm or `"Wake up to your music"`) → `AlarmSheet`
     - `Listening stats` → `ListeningStatsSheet`
     - `Sync with another device` → `DeviceSyncSheet`
     - `Playback health` → `PlaybackHealthSheet`
     - `Equalizer & Sound FX` (shows `Enabled • PRESET` or `Bypassed` + `"Tune"` accent pill) → `EqualizerSheet`
   - **SLEEP TIMER**: Chips (`Off`, `15 min`, `30 min`, `60 min`, `End of song`) + active countdown label.
   - **PLAYBACK SPEED**: Chips (`0.5×`, `0.75×`, `1.0×`, `1.25×`, `1.5×`, `2.0×`) + fine slider (`0.5..2.0`, step `0.05`).
5. **Download**:
   - **Offline Mode** switch (`"Show only downloaded & local songs and disable network streaming"`).
   - **AUDIO QUALITY**: Check list (`Original` — Best available source, `Balanced` — Standard bitrate, `Data saver` — ~50 kbps • ~1 MB/song).
   - **Saved songs** summary (`N songs on this device • X.X MB`).
   - **Android Storage**: `Keep a copy in the Music folder` switch + `Restore downloads from Music folder` button + status line.
   - **AUTO-DOWNLOAD**: `Liked songs` switch, `Wi-Fi only` switch, `Storage limit` chips (`1 GB`, `2 GB`, `5 GB`, `10 GB`, `No limit`) with current usage line.
   - **SMART DOWNLOADS** (`SmartDownloadsSettings`): `Smart downloads` switch → reveals `Liked songs` (Prioritize) switch, `Most played` chips (`Off`, `Top 25`, `Top 50`, `Top 100`, `Top 200`), `Storage limit` chips (`500 MB`, `1 GB`, `2 GB`, `5 GB`), summary (`N songs kept offline...`), `Run Smart Download Sync Now` accent pill, and `Clear Smart Downloads (N)` button (preserves manual downloads).
   - **PLAYLISTS TO KEEP DOWNLOADED**: Per-playlist switch rows.
   - **Storage Actions**: `Clear Cover Art Cache`, `Clear All Offline Downloads`.
6. **Backup & Restore**:
   - Status header (`N songs • D downloads • Auto-saved locally`).
   - Tool cards: `Device Sync (FRFSYNC1)` → `DeviceSyncSheet`, `Export Library Backup` (`save_backup_json`), `Import / Restore Backup` (`pick_backup_json`).
   - Actions: `Reset Settings to Defaults` (preserves library), destructive red-bordered `Clear all data` button → `ClearAllConfirm` dialog.
7. **Misc**:
   - Quick tool cards: `Music Alarm`, `Listening Stats`, `Playback Health`.
   - **Home Screen Widget Info Card**: Explains how to add the 4×1 FRF Music home-screen widget (long-press home screen → Widgets → FRF Music).
   - **Touch Gestures & Tips** list (MiniPlayer swipe left/right skip, swipe up expand, swipe down stop; NowPlaying drag down minimize, horizontal swipe switch view, double-tap art to like; Lyrics tap line to seek, long-press for Lyric Card; Queue/Playlist drag handle `⋮⋮` to reorder; Long-press tracks/playlists for options).
8. **App Info**:
   - `"FRF Music"` • `"Version 7.0 • Pure-Rust Native Android Edition"`.
   - Engine & offline explanation + GPL v3 notice (`Copyright © 2026 zaxs. Free software under GNU GPL v3.`) + `Source code` link (`open_url("https://github.com/zaxslikesu456-ship-it/FRF-Music")`).
   - Tool cards: `Open-source licenses` → `LicensesSheet`, `Welcome guide` → `WelcomeScreen`, `Playback health` → `PlaybackHealthSheet`.

### 6.3 Mobile Bottom Sheet Container Spec

- Dimmed full-screen backdrop `rgba(0, 0, 0, 0.80)` — tapping backdrop or pressing Android Back dismisses sheet.
- Sheet anchored to bottom (lifted above `ime_bottom` if keyboard active), full width (`max-w: 540dp` centered on tablets), `bg: pal.solid` (or `pal.surface`), top border `1dp pal.border`, top corners rounded **`24dp`**, `max-height: 88%–92%` of usable viewport, bottom padding `max(inset_bottom, 20dp)`.
- Top centered drag pill `48×5dp` (`CornerRadius::same(3)`, `with_alpha(pal.text_secondary, 90)`). Swiping down `>= 72dp` on header/pill dismisses sheet.
- Header: `38dp` rounded-12 icon tile (`pal.card`), `19sp` Bold title + `12sp` subtitle, right `40dp` `X` close button, bottom `1dp pal.border` divider.

### 6.4 ALL Modals & Bottom Sheets (1:1 Parity Checklist)

1. **`TrackOptionsSheet`** (`TrackOptionsMenuModal.tsx` + `ui.rs:2010`):
   - Header: `48×48dp` rounded-8 cover + title + `"Song, <artist>"` + right `40dp` circular `Info (i)` button (toggles rich Song Details) & `Download / ✓` button.
   - Rows (`48dp` min height, `22dp` icon, `16sp` SemiBold):
     1. `Play now` (when opened outside NowPlaying), `Start radio` (YT tracks)
     2. `Play next`, `Add to queue`
     3. `Add to playlist` → `AddToPlaylistSheet`
     4. `View Artist (<artist>)` (and `Go to album (<album>)` if album present)
     5. `Open in` (YouTube app `open_url` + Web Browser buttons)
     6. `Sleep Timer` (shows active value; expands inline or opens Sleep Timer sheet: `Off`, `15 Minutes`, `30 Minutes`, `45 Minutes`, `60 Minutes`, `End of this song` with `Check` mark)
     7. `Share this song` (Android Share sheet + clipboard copy)
     8. `Edit track info...` → `EditTrackSheet` (Title, Artist, Album, Genre fields + Save/Cancel)
     9. `Change picture` (`pick_image("track_cover", track.id)`) + `Use original picture` (if custom cover set)
     10. `Like song` / `Remove from Liked`
     11. **Rich Song Details** panel (`pal.card`, `1dp pal.border`): Artist, Album, Genre, Duration & Plays `×N`, Source (`Local File` / `Offline Cache` / `YouTube Stream` + file size), Audio Format (codec/bitrate/sample rate/channels), Disk Path (truncated), ID, plus pills `Share`, `Copy Track Link`, `Copy ID`.
     12. Danger red (`#f87171`): `Remove from playlist` (when in a playlist), `Remove from library`.
2. **`AddToPlaylistSheet`**:
   - Header `"ADD TO PLAYLIST"` + track title.
   - `"CREATE NEW PLAYLIST"` button → inline input + `Cancel` / `CREATE & SAVE`.
   - Scrollable playlist rows (`52dp` tall, `ListMusic` icon, name, `N tracks`, right `+ ADD` or accent `✓ ADDED` badge).
3. **`EqualizerSheet`** (`EqualizerModal.tsx` + `ui.rs:8667`):
   - Header: `Sliders` icon, `"Equalizer & FX"`, right `ENABLED` / `BYPASS` pill + `X`.
   - **Output Device & Per-Device Profiles card**: `Speaker`/`Headphones` icon, current device name (`output_device_changed` from Android), `Per-Device Audio Profiles` switch, `Save Profile for Current Device` pill + `✓ Saved` indicator.
   - **Volume Normalization** card with `ON`/`OFF` pill.
   - **Interactive Frequency Response Curve** (`height: 110–122dp`, `pal.surface`, `1dp pal.border`): `+12` / `0` / `-12` guide lines, Catmull-Rom smooth spline over 5 knots (`60Hz, 230Hz, 910Hz, 3.6kHz, 14kHz`) in `#a855f7 → #ec4899 → #3b82f6` gradient with `46`-alpha fill under curve. Direct touch-drag on graph adjusts nearest band (`±0.5 dB` snap).
   - **Presets** (`Reset Flat` right button): 10 built-in chips + user custom chips (with inline `X` delete) + `"Save current curve as preset..."` input & Save + `Export Presets` (clipboard + `save_backup_json`), `Import Presets` (`pick_backup_json`), `Paste JSON` expandable box.
     - Exact 10 Built-in Presets `[60Hz, 230Hz, 910Hz, 3.6kHz, 14kHz] / bass / surround`:
       - `Flat`: `[0, 0, 0, 0, 0] / 0 / 0`
       - `Bass Boost`: `[8, 6, 2, 0, 0] / 7 / 0`
       - `Rock`: `[5, 3, -1, 3, 5] / 3 / 2`
       - `Pop`: `[-1, 2, 5, 2, -2] / 2 / 1`
       - `Hip-Hop`: `[7, 5, 0, 2, 4] / 6 / 2`
       - `Electronic`: `[6, 4, -1, 3, 6] / 5 / 3`
       - `Jazz`: `[3, 2, 1, 2, 3] / 1 / 2`
       - `Classical`: `[4, 2, -1, 2, 4] / 0 / 4`
       - `Vocal Booster`: `[-3, -1, 5, 6, 2] / 0 / 1`
       - `Acoustic`: `[4, 2, 2, 3, 4] / 1 / 2`
   - **5-Band Graphic EQ (Mobile Horizontal Sliders!)**: **CRITICAL MOBILE RULE** — use horizontal rows (one per band: `60Hz Sub-Bass`, `230Hz Bass`, `910Hz Midrange`, `3.6kHz Upper Mid`, `14kHz Treble`) so vertical sheet scrolling is NEVER hijacked by vertical sliders! Right `+X dB` readout is tappable to reset that band to `0 dB`.
   - **Sound Enhancers**: `Bass Boost` (`0..10`, `0%..100%`), `3D Spatial Surround` (`0..10`, `0%..100%`), `Stereo Balance` (`L .. Center .. R`, double-tap or `Center` button resets), `Mono Audio` switch, `Preserve Vocal Pitch` switch.
   - Sticky footer `"Done"` accent button.
4. **`PlaylistMenuSheet`**: Open, Pin/Unpin to top, Play, Shuffle, Rename, Edit description, Change picture (`pick_image("playlist_cover", pid)`), Use original picture, Copy `FRFPL1` share code, Export CSV / M3U, Remove duplicates, Duplicate playlist, Delete playlist (danger red).
5. **`ImportPlaylistSheet`**: 4 phases (`input` → `preview` → `importing` → `done`):
   - `input`: Help copy (YouTube playlist URL, Spotify link, `FRFPL1:` share code, song list one-per-line, CSV), multiline textarea, `Choose a file` button, error line, `Continue` CTA.
   - `preview`: `"Found N songs..."`, amber notice if Spotify >100 truncation possible, editable `PLAYLIST NAME` field, first 30 song previews (`and X more...`), `Back` + `Import N songs`.
   - `importing`: `"Adding songs... done of total"`, accent progress bar, missed counter, `Cancel`.
   - `done`: `56dp` accent `Check` circle, `"Added N songs"`, skipped count, `"Find it in Library > Playlists."`, `Done`.
6. **`ImportSongsSheet`**:
   - Triggered by Library local file/folder pickers OR incoming Android `SEND`/`VIEW` audio intents.
   - Header: `FileAudio` icon, `"Import songs"`, `{N} songs · {S} not audio, skipped`.
   - When `rows > 1`: `"One picture for all"` button (`pick_image`).
   - Per-file card (`pal.card`, `1dp pal.border`): `76×76dp` tappable cover (embedded tag art or colorful generated letter cover + corner `ImagePlus` + reset `RotateCcw` if custom), editable `Title` & `Artist` underlines, filename + duration subline, remove `Trash2`.
   - Footer full-width pill button (`bg: text_primary, fg: bg_primary`): `"Add 1 song"` / `"Add N songs"`.
7. **`ListeningStatsSheet`**:
   - 2×2 grid of `Stat` cards (`Today`, `This week`, `Last 30 days`, `All time`).
   - Streak card (`Flame` orange `#fb923c`, `N days in a row`, `Longest streak: M`, right `Copy Summary` pill).
   - `LAST 14 DAYS` vertical bar chart (`height: 112dp`, 14 accent columns + day labels, tap shows day tooltip).
   - `TOP ARTISTS` ranked list with horizontal accent fill bars.
   - `TOP SONGS` (top 8, clickable to play) with rank, `36dp` cover, title/artist, `Nx` play count.
8. **`PlaybackHealthSheet`**:
   - **Live Android System Telemetry Card** (`pal.card`): `Memory` (process RSS MB from `/proc/self/statm`), `Audio Output` (active device name + output sample rate e.g. `48.0 kHz`), `Active Stream` (codec/bitrate + source or `Idle`), `Offline Cache` (`N tracks · X MB`).
   - Full-width `"Run a test now"` / `"Test Playback"` accent button + test result note.
   - Stream source summary cards (status dot: emerald `#34d399` Working, amber `#fbbf24` Unreliable, red `#ef4444` Failing; `ok/fail` counts, avg ms, last error) + recent stream resolution log (`OK`/`FAIL`, source, ms, error).
   - Footer: `"Copy report"` + `Trash2` Clear Log.
9. **`AlarmSheet` + `AlarmRingingOverlay`**:
   - `AlarmSheet`: `Alarm on` switch (requests Android 13 notification permission), large `44sp` HH:MM time selector (`+`/`−` hour/min steppers or picker), Repeat chips (`Once`, `Every day`, `Weekdays` + `Sun..Sat` individual chips), Music source dropdown (`Liked songs`, `Made for you` mixes, `Your playlists`), `Volume rises over` chips (`15 sec`, `30 sec`, `1 min`, `2 min`, `5 min`), `Snooze for` chips (`5 min`, `10 min`, `15 min`), exact-alarm permission warning banner with `Allow alarms` (`open_exact_alarm_settings`).
   - `AlarmRingingOverlay` (`z-300`, `bg: black/90`): centered `rounded-24` card (`p: 28dp`), `64dp` circular `AlarmClock` icon, `"Alarm"`, `48sp` Bold current time, `"Playing <source>"`, full-width `52dp` accent `"Stop"` pill, secondary `"🌙 Snooze N min"` pill. Volume ramps linearly from `3%` to saved volume over `rampSeconds`; plays 880Hz fallback beep if track list empty.
10. **`DeviceSyncSheet`** (`FRFSYNC1`):
    - 2-tab toggle: `Send from this device` | `Receive here`.
    - `Send`: 2×2 counts (`Playlists`, `Liked songs`, `History`, `Listening days`), QR card (white container, up to 6 numbered parts with `< Code X of Y >` pager for lite payload, or "too big for QR" note), action buttons `Save file`, `Copy code` (`FRFSYNC1:...`), `Share file`.
    - `Receive`: Paste textarea, `Choose backup file` button, validation error, Merge Preview card (`This code contains...` / `New on this device...` + `Merge into this device` accent CTA), Done summary card.
11. **`LyricCardSheet`**:
    - Renders **`1080×1350` (4:5 portrait) PNG** (`lyricCard.ts`): gradient `#2b1b4a → #0c0c14` + blurred cover `opacity 0.55` + `black/45` overlay; `90px` horizontal padding; dimmed before/after lines `44px SemiBold white@45%`; main lyric `76px ExtraBold white`; footer `150×150px` rounded-22 cover + `46px` title + `36px` artist + `"FRF Music"` `28px white@40%` watermark.
    - Preview image (`aspect-[4/5] rounded-16`) + 3 equal footer buttons: `Share` (`share_image`), `Save` (saves PNG), `Copy` (copies `"<line>"\n<title> - <artist>`).
12. **`CastSheet`**:
    - Header `"Play on TV"`, subtitle `"TVs on the same Wi-Fi as this device"`, `RefreshCw` scan button, `X`.
    - Active casting `"Stop casting"` card; discovered Chromecast/DLNA device rows (`Cast`/`Tv` icon, name, protocol & model, spinner/check); scanning/empty help state.
13. **`WelcomeScreen`** (first launch & after Clear All Data, `z-300`):
    - Full-screen `pal.primary` with top radial accent glow (`28% -> transparent`).
    - `80×80dp` black circular badge with `40dp` white `Music2` icon, `"Welcome to FRF Music"` (`28sp` ExtraBold), subtitle.
    - 3 feature cards (`Find any song`, `Lyrics that follow along`, `Listen offline`) in `pal.surface`.
    - `"CHOOSE YOUR LANGUAGE"` 2-column grid of all 14 languages (selected = inverted `bg: text_primary, fg: bg_primary` + `Check`).
    - Sticky bottom full-width pill button `"Get started →"`.
14. **`LicensesSheet`**: Search input (`"Find a library"`) + scrollable monospace `THIRD_PARTY_NOTICES.txt` viewer filtered by `----` blocks.
15. **`LyricsManagerSheet`**: 2 tabs (`Pick Version` with LRCLIB search box + `SYNCED`/`PLAIN` candidate cards + `Use`; `Custom / Paste .lrc` with multiline monospace editor + `+ Stamp [mm:ss.xx]` live stamper + `Load .lrc / .txt` via `pick_lrc_file` + `Save Lyrics`) + `Reset Auto` button.
16. **Simple Confirmation / Input Sheets**: `CreatePlaylistSheet`, `RenamePlaylistSheet`, `ClearAllConfirmSheet` (red destructive confirm).
17. **Long-Press `ContextSheet`**: Mobile bottom sheet triggered by `>= 420ms` long-press (with `haptic("heavy")`) on tracks, playlists, queue items, or recent search items — presents full-width `48dp` action rows.
18. **Floating Toast / Download Banner**: Centered horizontally above `MiniPlayer + BottomNav` (offset `bottom: bottom_chrome_h + 14dp`), `CornerRadius::same(20)`, `bg: pal.card`, `1dp pal.highlight` border, `px: 16dp, py: 8dp`, `13sp` Bold `pal.text_primary`, auto-dismiss `2.5–3.5s`.

---

## 7. Android Identity, Launcher Icon, Splash & Home Screen Widget

Copied 1:1 from `c:\FRF\android\app\src\main\res\` into `c:\FRF\android-rust\app\src\main\res\`:

- **App Identity**:
  - `applicationId`: `com.frf.music`
  - `app_name` / `title_activity_main`: `FRF Music`
  - `versionCode`: `42`, `versionName`: `7.0.0-rust`, `minSdk`: `26`
  - `MainActivity`: `launchMode="singleTask"`, handles `MAIN/LAUNCHER`, `SEND` (`audio/*`), `SEND_MULTIPLE` (`audio/*`), `VIEW` (`content`/`file`, `audio/*`).
- **Launcher Icon**:
  - Adaptive icon (`mipmap-anydpi-v26/ic_launcher.xml` & `ic_launcher_round.xml`): background `#000000` (`@color/ic_launcher_background`), foreground `@mipmap/ic_launcher_foreground`, plus legacy PNGs across `mdpi`, `hdpi`, `xhdpi`, `xxhdpi`, `xxxhdpi`.
- **Splash Screen**:
  - Theme `AppTheme.NoActionBarLaunch` (`parent="Theme.SplashScreen"`), background `@drawable/splash` (portrait & landscape density drawables).
- **Status Notification Icon**:
  - `@drawable/ic_stat_music` (`24×24dp` solid white music note vector).
- **Home Screen Widget (`PlayerWidgetProvider`)**:
  - Metadata (`xml/player_widget_info.xml`): `4×1` cells (`minWidth: 250dp`, `minHeight: 70dp`, `minResizeWidth: 180dp`, `minResizeHeight: 60dp`, `resizeMode: horizontal|vertical`, `widgetCategory: home_screen`, `updatePeriodMillis: 0`).
  - Layout (`layout/widget_player.xml`):
    - Root container: `@drawable/widget_bg` (`#F2121212`, `corners: 22dp`), horizontal, `padding: 10dp`.
    - Cover (`widget_cover`): `56×56dp`, `centerCrop`, placeholder `@drawable/widget_cover_placeholder` (`#2A2A2A` radius `12dp` + centered `28dp` `ic_stat_music`); active cover center-cropped & scaled to `256×256px` max for Binder safety; shows `@mipmap/ic_launcher` when idle.
    - Info (`widget_info`, `marginStart: 10dp, marginEnd: 4dp, weight: 1`):
      - Title: `14sp Bold #FFFFFF`, 1 line ellipsis (idle: `"Nothing playing"`).
      - Artist: `12sp #B3FFFFFF`, 1 line ellipsis (idle: `"Tap to open FRF Music"`).
    - Controls (`widget_controls`, visible only while `PlaybackService` is active; `GONE` when idle):
      - `widget_prev`: `36×36dp` (`padding: 6dp`, `@drawable/ic_widget_prev`, oval ripple `#33FFFFFF`)
      - `widget_play`: `40×40dp` (`padding: 6dp`, `@drawable/ic_widget_play` / `ic_widget_pause`, oval ripple `#33FFFFFF`)
      - `widget_next`: `36×36dp` (`padding: 6dp`, `@drawable/ic_widget_next`, oval ripple `#33FFFFFF`)
    - Broadcast Actions: `com.frf.music.widget.PREV`, `com.frf.music.widget.TOGGLE`, `com.frf.music.widget.NEXT` forwarded to `PlaybackService`; tapping root/cover/info launches `MainActivity` (`FLAG_ACTIVITY_SINGLE_TOP | FLAG_ACTIVITY_CLEAR_TOP`).
