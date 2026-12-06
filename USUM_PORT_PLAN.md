# Pokémon Eclipse — Master Technical Plan & Roadmap

## 1. Core Architecture & Upstream Strategy
- **Project Identity:** **Pokémon Eclipse** — native Android (`arm64-v8a`, **no JIT emulator**) *Pokémon Ultra Sun* (`00040000001B5000`) & *Pokémon Ultra Moon* (`00040000001B5100`) port (`SteveMcK01/pokemon-eclipse`, branch `android-handheld`, local workspace `~/pokemon-eclipse`, Android display name `Pokémon Eclipse`, `applicationId` `io.github.stevemck01.pokemoneclipse`). Optimized for Samsung Galaxy Z Fold & modern Android phones; do not run or suggest desktop builds unless explicitly requested.
- **Engine & Android Base:** Forked from [`Sekyleky/Zakuroishi`](https://github.com/Sekyleky/Zakuroishi) (MIT — Rust + Vulkan 1.3 + HD texture packs up to 3× + frame generation + foldable/dual-screen support + Android NDK/APK CI).
- **On-Device ROM Recompiler (`title.so`):** Ports `android/src/builder.rs` and `Builder.java` from [`whovian64/pocket-native`](https://github.com/whovian64/pocket-native) (MIT) into our `Zakuroishi` fork so players select a decrypted `.3ds`/`.cci` Ultra Sun or Ultra Moon ROM and compile native ARM64 `title.so` right on the phone (zero PC build step).
  - **Strict ABI 5 Rule:** Targets `Zakuroishi`'s upstream [`fearkov/3dsrecomp`](https://github.com/fearkov/3dsrecomp) **ABI 5** exclusively (omitting Pocket Native's `-DRECOMP_FASTMEM` and custom fastmem ABI flags). Verifies `/system/bin/linker64` execution of downloaded `clang`/`ld.lld` on Samsung One UI (Android 14–16), with a clean fallback to bundling compiler binaries as `lib*.so` in `jniLibs` (`useLegacyPackaging = true` / `extractNativeLibs = true`).
  - **Update Persistence & PK Forge Save Compatibility:** Updating the APK must **never** wipe saves or force re-decrypting/re-extracting/re-building the ROM. Keep persistent release APK signing, stable `applicationId` (`io.github.stevemck01.pokemoneclipse`), persistent storage for compiled `title.so` and imported ROM data (rebuilding only when explicitly triggered or when hook/ABI versions change), and standard Gen 7 `main` save files (`441,856` bytes with valid checksums) fully compatible with **PK Forge**.
- **USUM Reverse-Engineering & Data References:** Pairs native recompiler/runtime function hooks and Alola GARC/save parsing with [`ShiromiyaG/Solstice`](https://github.com/ShiromiyaG/Solstice) (CC0-1.0 matching C++ USUM v1.2 decompilation), [`tylergraydev/UltraSunnyMoon`](https://github.com/tylergraydev/UltraSunnyMoon) (USUM Ghidra/REA analysis), and Gen 7 GARC/save format specifications.
- **ROM & BYOD Legal Strategy:** Strictly BYOD — never commit ROMs, encryption keys, `title.so`, or extracted game assets.
- **Gen 7 In-Game UI Parity:** Never copy Gen 5's Kosmos style. All companion panels, radar cards, Pokédex lookup screens, area maps, and PiP LCD interiors must replicate **USUM's native Gen 7 Alola / Rotom-Dex in-game UI** so every added feature looks like an authentic part of the core game (keeping the optional outer Gen 1 Kanto Pokédex vs. Classic Slate overlay hardware frame switcher).

---

## 2. Phased Feature Roadmap (Priority First, Foundation -> Living Overworld)

### Phase 0: Foundation, On-Device Builder & Android CI (Implemented — Pending Galaxy Z Fold Device Verification)
1. **Repository Fork, Docs & App Identity (Done):** Based on `Sekyleky/Zakuroishi` at `SteveMcK01/pokemon-eclipse`, cloned to `~/pokemon-eclipse`, established `AGENTS.md` and `USUM_PORT_PLAN.md`, and configured Android display name (`Pokémon Eclipse`) and stable `applicationId` (`io.github.stevemck01.pokemoneclipse`).
2. **Signed Rolling Android CI (Done):** Configured `.github/workflows/build_android.yml` (`android-check`, `java-checks`, `build_apk` with `ECLIPSE_VERSION_CODE=$((9300000 + RUN_NUMBER))`, `ECLIPSE_VERSION_NAME=<short-sha>`, `ANDROID_KEYSTORE*` secrets for seamless in-place APK upgrades, and `publish_latest` updating `eclipse-android-latest`).
3. **On-Device Upstream-ABI Builder Port (Implemented — Pending Galaxy Z Fold Boot Test):** Ported on-device ROM builder (`crates/zakuro-android/src/builder.rs`, `Builder.java`, `tools/fetch_android_llvm.py`, freestanding `llvm-include/{math,string}.h`, and `GameImport.installBuilt`/`replaceCodeFromFile`) targeting `Zakuroishi`'s pinned `fearkov/3dsrecomp` ABI (`ABI 8`, `OLDEST_ABI = 4`, zero `-DRECOMP_FASTMEM`), bundling SHA-256-verified ARM64 LLVM 18.1.8 as `lib/arm64-v8a/libeclipse_llvm.so` (`extractNativeLibs="true"`) with automatic direct + `/system/bin/linker64` execution probing, persisting `game.3ds`, `title.so`, and **PK Forge**-compatible `savedata/<TITLE_ID>/user` across APK updates, and remaining to be device-verified on Galaxy Z Fold with *Pokémon Ultra Sun* (`00040000001B5000`) & *Pokémon Ultra Moon* (`00040000001B5100`).
4. **Native & Java Crash Log Exporter (Done):** Implemented `crates/zakuro-android/src/crash.rs` (64 KiB `sigaltstack` fatal POSIX signal handler + panic logging into `eclipse_crash.log`), `CrashHandler.java` (across `Launcher`, `Game`, and `Builder`), `eclipse_build.log` capture + `Downloads/pokemon-eclipse-build.log` failure share, and `Diagnostics.java` export (`Menu → Export diagnostics…`).

### Phase 1: Gen 1 Kanto Pokédex UI, Touch Controls & Core Gen 7 QoL (Planned)
1. **Custom Virtual 3DS Controller (Vulkan/OpenGL Overlay):**
   - Non-overlapping mitered D-pad, Poké Ball split-ring `A`/`B`/`X`/`Y` face buttons, responsive Circle Pad, and single bottom-center symbolic control row (`L`, `SEL`, `PAD`, `PIP`, `FF`, `DEX`/`MENU`, `STA`, `R`) between the D-pad and face-button clusters.
   - Simultaneous bottom-screen touch input (zero bleed-through from virtual buttons/modals), battle auto-hide (preserving manual `PAD` toggle and pre-battle visibility on exit), and dynamic UI avoidance insets.
2. **Switchable Hardware Themes & Foldable Layouts:**
   - **Gen 1 Kanto Pokédex** (default — crimson outer hardware bezel, hinge chrome, glowing blue camera lens, R/Y/G LEDs, `DEX` menu pill) and **Classic Slate** outer overlay hardware themes, paired with **native Gen 7 USUM in-game UI styling** inside companion/settings/PiP LCD screens.
   - One-Screen / widescreen & dual-screen layout options tuned for Galaxy Z Fold unfolded/folded states and aspect ratios.
3. **Custom External Save Folder, Atomic Backups & Persistent Settings:**
   - Android SAF `Choose Save Folder...` / `Reset to Default` workflow storing **PK Forge**-compatible Gen 7 `main` save files in a user-accessible folder, plus 3 atomic save backup/restore slots (`backups/`).
   - Persistent INI/TOML settings store (`<profile_dir>`) synchronized live between Android/Java, overlay UI, and native runtime.
4. **Core Gen 7 QoL & Mechanics:**
   - **Trade Evolution Fixes:** Pure trade evolutions evolve by level-up; held-item trade evolutions trigger on level-up while holding the item; Karrablast/Shelmet evolve via counterpart in party or level-up.
   - **Hard Trial/Kahuna Level Caps:** Enforce progressive Island Challenge Trial, Grand Trial (Kahuna), and Pokémon League level caps in battle EXP calculation.
   - **Fast-Forward & Instant Text / Cutscene Speed-Up:** `2x`/`3x`/`4x`/`Max` Fast-Forward (bottom-row `FF` pill + settings selector) keeping audio at **1× speed/pitch**, paired with **Instant Text** and **Cutscene Speed-Up**.
   - **Shiny Odds Multiplier:** Configurable odds (`Vanilla 1/4096`, `1/1024`, `1/256`, `1/64`, `100%`) across wilds, SOS allies, static encounters, Ultra Wormholes, gifts, and eggs while preserving nature, gender, and ability slot.
   - **No Random Encounters & Always-Bite Fishing:** Field encounter suppression toggle and guaranteed bites at fishing / bubbling spots.
   - **Clock / 12-Hour Day-Night Override:** Live 12-hour day/night & clock override so players can trigger Ultra Sun / Ultra Moon time-of-day evolutions and encounters at any real-world hour.
   - **Gotta Catch 'Em All! Mode:** Merge Ultra Sun and Ultra Moon exclusives (including fossils, Alolan forms, Ultra Beasts such as Buzzwole/Pheromosa, Kartana/Celesteela, Blacephalon/Stakataka, and paired/opposite legendaries), Island Scan, and Ultra Wormhole targets, plus built-in Mythicals/Events (**Magearna**, **Marshadow**, **Zeraora**, **Ash-Greninja**, and Dusk-form Rockruff).

### Phase 2: Companion Suite, 3-Screen PiP HUD & Gen 7 Battle HUD (Planned)
1. **Collapsible Top-Left 3-Screen PiP HUD (Native Gen 7 USUM In-Game UI Style):**
   - Toggled from the bottom-row `PIP` pill (with Egg-ready alert LED), featuring finger drag-to-scroll (momentum + tap suppression) and upscaled readable radar cards styled to match USUM's native Alola UI.
   - Cycles live between:
     1. **Alola Route & SOS Radar:** Current zone/sub-table encounters, SOS call-for-help ally pools, time/weather modifiers, `CATCH 'EM ALL` badge, and Pokédex `[C]`/`[S]`/`[N]` status.
     2. **Live Mini-Map:** Smooth sub-tile player tracking, exits/warps, uncollected items, Zygarde Cells, and Totem Stickers.
     3. **Paniola Nursery & Eggs:** Active Nursery parents, egg-ready banner, cycle step countdown, and party egg hatch progress bars.
2. **Companion Suite (Native Gen 7 USUM In-Game UI Style):**
   - **ROM-Driven Alola / National Pokédex Lookup:** Searchable A–Z & dex-number lookup styled to match USUM's native Alola Pokédex/Rotom-Dex UI and parsed directly from the user's USUM GARC tables — displaying base stats + BST, types, abilities (`[HA]`), breeding/catch metadata, clickable evolution chains (honoring Trade Evolution Fixes), Level-Up/TM/Egg/Tutor learnsets, Alola/Island Scan/Wormhole habitats, audio cries, and automatic Party + PC Box → Pokédex registration sync.
   - **PC Box & Bag Auto-Sorter:** Overworld-safe single/all PC Box sorting (Dex #, Name, Level, Type, Shiny First) and Bag pocket sorting (Game Order, Name, Quantity, Item ID, including Z-Crystals and Roto Powers).
   - **Egg Step Counter & Paniola Nursery Preview:** Per-Egg hatch step countdowns & progress bars (detecting Flame Body / Magma Armor 2× acceleration) and Paniola Ranch Nursery preview (compatibility, offspring species, Alolan form & Everstone nature inheritance, Destiny Knot 5-IV inheritance, Egg/TM moves, and Masuda/Shiny Multiplier odds).
3. **Live Gen 7 Battle Type-Effectiveness Pills:**
   - Render `4x`/`2x`/`1/2`/`1/4`/`0x` move effectiveness pills directly on the Gen 7 battle move cards — working **even on unseen species** (removing vanilla's seen-only restriction) and fully **ability-aware** (Levitate, Mold Breaker / Teravolt / Turboblaze, Disguise, Prism Armor, Solid Rock / Filter, Flash Fire, Water Absorb / Dry Skin / Storm Drain, Volt Absorb / Motor Drive / Lightning Rod, Sap Sipper, Wonder Guard, Thick Fat, Heatproof, Scrappy, etc.).

### Phase 3: Recompiler Function Hooks, Cartography Map & Shortcuts (Planned)
1. **Field & Battle Convenience Recompiler Hooks:**
   - **Poké Ride Freedom & Quick-Use + Dig/Fly Shortcuts:** Instant Poké Ride summoning (Tauros, Stoutland, Lapras, Charizard Glide, Mudsdale, Sharpedo, Machamp) plus one-tap Charizard Glide / Dig fast-exit shortcuts.
   - **Portable PC Box Access (In-Game Start/X Menu):** Integrate Portable PC Box access directly into the **in-game Start/X menu** so players open the native Gen 7 PC Box screen straight from the core game's pause menu while free-roaming, with cutscene/battle/Trial/comm/transition guardrails.
   - **"Use Another Repel?" Prompt (or Instant Toggle):** Prompt on Repel expiration showing remaining Repel/Super/Max Repel stock in the Bag (or optionally auto-reuse).
   - **Poké Ball Quick-Throw Carousel:** `< [Poké Ball + Qty] >` quick-throw carousel directly on the wild/SOS battle command menu enforcing Gen 7 capture preconditions (single targetable wild Pokémon, multi-foe SOS guard, Ultra Beast / Beast Ball support) and remembering the last ball thrown.
2. **Alola Cartography Overhead Area Map (Native Gen 7 USUM In-Game UI Style):**
   - Interactive top-down area map styled to match USUM's native Rotom-Dex map & UI, with touch drag-pan and tap-to-track waypoints (`ITEMS`, `EXITS`, `NEARBY` tabs).
   - Visualizes elevation contour drop-shadows, auto-tiled terrain (grass, dark grass, water shorelines, directional ledges, cliffs, caves), Totem/trainer sight cones (undefeated vs. defeated), uncollected **Zygarde Cells/Cores**, **Totem Stickers**, visible item balls, hidden Stoutland Search items, categorized warps, and off-screen directional arrows.

### Phase 4: Custom Player Outfits & 3D Living Overworld (Planned)
1. **Custom Trainer Outfit / Model / Texture Packs:**
   - Pack discovery under `<save_dir>/player_packs/` + integration with `Zakuroishi`'s HD texture/mod pipeline (up to 3×) so players can swap custom trainer outfits, textures, or models cleanly across overworld and battle scenes.
2. **3D Following Pokémon & Overworld Wild Pokémon:**
   - Native recompiler hooks leveraging USUM's built-in 3D overworld walking/running Pokémon models and animations (resolved via `Solstice` / `UltraSunnyMoon` and USUM model GARC archives):
     - **3D Following Pokémon:** Spawns and animates the lead conscious party Pokémon trailing along a smooth breadcrumb path with walk/run animation matching, ground shadows, corridor/warp cleanup, and `A`-button cry/interaction.
     - **3D Overworld Wild Pokémon:** Spawns visible roaming wild Pokémon from live zone/SOS/Gotta Catch 'Em All! tables (including water spawns & ground shadows), live shiny overworld models synced to battle generation, configurable density + off-screen despawn grace timer, and contact / `A`-button wild encounter triggering.
