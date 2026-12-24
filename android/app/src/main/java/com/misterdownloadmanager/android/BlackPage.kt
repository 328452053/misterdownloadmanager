package com.misterdownloadmanager.android

/**
 * A small picture of the page's area as the screen shows it, row by row, and which of its points
 * something of MDM's own covers (a message, the Video found chip): those say nothing about the page.
 */
class PagePicture(private val px: IntArray, private val w: Int, private val h: Int, private val covered: BooleanArray? = null) {
    /**
     * How much of the picture, from its top, was never drawn (0 to 1): pure black from side to side,
     * and under it nothing but one colour. The strip is what #3694's third picture shows: black at
     * the height the page had with the keyboard open, white below. 0 when anything is drawn, or
     * when the black is a small part.
     */
    fun undrawn(): Float {
        var black = 0
        while (black < h && row(black) { it and RGB == 0 }) black++
        if (black < h * LEAST) return 0f
        // The row where the two meet is a mix of both once scaled down: it isn't asked.
        var rest: Int? = null
        for (y in black + 1 until h) {
            if (!row(y) { c -> (rest ?: (c and RGB).also { rest = it }) == c and RGB }) return 0f
        }
        return black.toFloat() / h
    }

    /** Whether every point of row `y` that shows the page passes. */
    private inline fun row(y: Int, passes: (Int) -> Boolean): Boolean {
        for (i in y * w until (y + 1) * w) if (covered?.get(i) != true && !passes(px[i])) return false
        return true
    }

    companion object {
        private const val RGB = 0xFFFFFF
        private const val LEAST = 0.4f
    }
}

/**
 * What a page says of itself while its picture is black ([ASK]): the points of the screen where it
 * has a plain background that isn't black, with nothing over it that could be (a picture, a video,
 * a canvas, a frame, a filter).
 */
object LitPoints {
    /** Points enough to say the black isn't the page's own. */
    private const val ENOUGH = 3

    /** `answer`, as WebView hands it over (a JSON string, "x,y x,y" in hundredths), names enough points inside the black part. */
    fun inside(answer: String?, undrawn: Float): Boolean =
        answer.orEmpty().trim('"').split(' ').count { p ->
            val y = p.substringAfter(',', "").toFloatOrNull()
            // Clear of the black's edge.
            y != null && y / 100f < undrawn - 0.02f
        } >= ENOUGH

    /**
     * Asked only while the picture is black. A point counts when, from the topmost element down,
     * the first background that isn't see-through is one plain, opaque colour lighter than
     * #101010. Anything that could make it black after all takes the point out: media, a background picture,
     * a filter, a blend or an opacity on the way up, a layer that takes no touches (hit tests don't
     * name it), a ::before or ::after laid over it, a dialog. A page with no words says nothing.
     */
    val ASK = """
        (function(){ try {
          var d = document, b = d.body;
          if (d.visibilityState !== 'visible' || d.fullscreenElement || !b || !b.innerText.trim()) return '';
          if (d.querySelector('dialog[open]')) return '';
          var W = innerWidth, H = innerHeight, v = window.visualViewport;
          var all = d.querySelectorAll('*'), veils = [];
          if (all.length > 20000) return '';
          for (var i = 0; i < all.length; i++) { var s = getComputedStyle(all[i]);
            if (s.pointerEvents === 'none' && (s.position === 'fixed' || s.position === 'absolute')) {
              var r = all[i].getBoundingClientRect(); if (r.width * r.height > W * H / 50) veils.push(r); } }
          function laid(e, p) { var s = getComputedStyle(e, p);
            return s.content !== 'none' && s.content !== 'normal' && (s.position === 'fixed' || s.position === 'absolute'); }
          function clean(e) { for (; e; e = e.parentElement || (e.getRootNode && e.getRootNode().host)) { var s = getComputedStyle(e);
            if (s.filter !== 'none' || s.mixBlendMode !== 'normal' || +s.opacity !== 1 || (s.maskImage || 'none') !== 'none') return false; }
            return true; }
          var media = /^(img|video|canvas|iframe|frame|embed|object|svg|picture|audio)$/i;
          // One background: true, a plain colour that isn't black; false, black or not known; null, see-through.
          function plain(s) {
            if (s.backgroundImage !== 'none' || (s.backdropFilter || 'none') !== 'none') return false;
            var c = /^rgba?\((\d+), (\d+), (\d+)(?:, ([\d.]+))?\)$/.exec(s.backgroundColor); if (!c) return false;
            var a = c[4] === undefined ? 1 : +c[4];
            return a === 0 ? null : a === 1 && Math.max(+c[1], +c[2], +c[3]) > 16;
          }
          function lit(x, y) {
            for (var i = 0; i < veils.length; i++) { var r = veils[i];
              if (x >= r.left && x <= r.right && y >= r.top && y <= r.bottom) return false; }
            var at = d.elementsFromPoint(x, y); if (!at.length) return false;
            for (var k = 0; k < at.length; k++) { var e = at[k];
              if (media.test(e.localName) || e.ownerSVGElement || e.shadowRoot || e.localName.indexOf('-') > 0) return false;
              if (!clean(e)) return false;
              if (laid(e, '::before') || laid(e, '::after')) return false;
              var g = plain(getComputedStyle(e)); if (g !== null) return g;
            }
            // See-through all the way down: the body's background fills the screen under its end
            // too; with none, WebView's own white, or its near-black in the dark.
            var g = plain(getComputedStyle(b)); return g === null || g;
          }
          var out = [];
          for (var gy = 0; gy < 9; gy++) for (var gx = 0; gx < 5; gx++) {
            var fx = (gx + .5) / 5, fy = (gy + .5) / 9;
            if (lit(v ? v.offsetLeft + fx * v.width : fx * W, v ? v.offsetTop + fy * v.height : fy * H))
              out.push(Math.round(fx * 100) + ',' + Math.round(fy * 100));
          }
          return out.join(' ');
        } catch (e) { return ''; } })();
    """.trimIndent()
}

/**
 * Watches one page until it is known to be drawn, or not (#2736). On some phones WebView loads a
 * page and its area stays pure black; the likely place is WebView's drawing with the phone's
 * graphics chip, so the page is then tried without it ([Verdict.TRY]). A page that then shows may
 * only have been late, so the chip gets it back once ([Verdict.AGAIN]), and drawing without the
 * chip is kept only when the page turns black again.
 *
 * On such a phone Android's drawing thread can hang, and the app's main thread with it (#3694), so
 * nothing here waits for either: every question ([Side]) is a call that returns at once, its answer
 * comes back whenever it comes, and the time it may take is counted here, on a thread of its own
 * (`after`: runs a block on it, so many ms later). `start`, `shown` and `stop` may be called from
 * any thread. `givenBack`: the chip already had this page back once, so a try that shows it is
 * enough: a page never goes back and forth twice.
 */
class PageLook<P : Any>(
    private val side: Side<P>,
    private val givenBack: Boolean,
    private val after: (Long, () -> Unit) -> Unit,
    private val decided: (Verdict) -> Unit,
) {
    interface Side<P> {
        /** Where the page is on the screen; null while something is over it (asked of the main thread). */
        fun place(answer: (P?) -> Unit)

        /** The picture of it (of the whole screen where `place` isn't known); null when Android gives none (asked of the drawing thread). */
        fun picture(place: P?, answer: (PagePicture?) -> Unit)

        /** [LitPoints.ASK] asked of the page. */
        fun ask(answer: (String?) -> Unit)
    }

    enum class Verdict {
        /** The page isn't drawn: try it without the graphics chip. */
        TRY,

        /** Tried, and there it is: the chip once more, as the page may only have been late. */
        AGAIN,

        /** Black again with the chip, or shown by a second try: pages are drawn without it from now on. */
        KEEP,

        /** The chip shows it after all: nothing is kept. */
        CHIP,

        /** Tried, and there it is, but the page never answered (it may only have been slow): this page alone. */
        ONCE,

        /** Tried, and still black: the chip isn't why. Back to it. */
        BACK,

        /** The drawing thread doesn't answer: the choice is written down at once, as the app may be about to be closed. */
        HUNG,

        /** It answered after all: the choice is taken back. */
        NOT_HUNG,
    }

    // Only on `after`'s thread from here on, but for `over`.
    @Volatile
    private var over = false
    private var shown = false
    private var phase = Phase.FIRST
    private var hung = false
    private var pageSilent = false
    private var looks = 0
    private var lit = 0
    private var silent = 0
    private var hidden = 0
    private var place: P? = null
    private var round = 0

    private enum class Phase { FIRST, TRYING, AGAIN }

    /** Nothing more is looked at: decided, or its looks are used up. */
    val isOver: Boolean get() = over

    /** From the page's start: until it is [shown], only a drawing thread that hangs counts. */
    fun start() = after(0) { next() }

    /** The page says it is on the screen: its picture counts from now on. */
    fun shown() = after(0) {
        if (!over && !hung && !shown) {
            shown = true
            looks = 0
            next()
        }
    }

    /** What lay over the page is gone: on with the looks where they were. */
    fun uncovered() = after(0) {
        hidden = 0
        if (!over && !hung) next()
    }

    fun stop() {
        over = true
    }

    private fun next() {
        val mine = ++round
        val wait = (if (phase == Phase.AGAIN) ONCE_MORE else if (shown) LOOKS else BEFORE).getOrNull(looks)
        if (wait == null) {
            when {
                phase == Phase.TRYING -> end(Verdict.BACK)
                phase == Phase.AGAIN -> end(Verdict.CHIP)
                // A page that isn't shown yet is still to come.
                shown -> over = true
            }
            return
        }
        after(wait) { if (mine == round && !over) look(mine) }
    }

    private fun look(mine: Int) {
        await(PLACE_MS, side::place) { answered, at ->
            if (mine != round) return@await
            if (answered && at == null) {
                // The tabs, the settings or a video over the page: later, with nothing counted;
                // after a while, not before it is [uncovered].
                if (++hidden <= HIDDEN) next()
                return@await
            }
            if (answered) hidden = 0
            // The main thread hangs: the picture is asked for where the page was, as it tells
            // whether the drawing thread is what it waits for.
            val where = at ?: place
            place = where
            looks++
            await(PICTURE_MS, { a -> side.picture(where, a) }, late = { if (hung) { hung = false; end(Verdict.NOT_HUNG) } }) { drawing, picture ->
                when {
                    !drawing -> {
                        hung = true
                        decided(Verdict.HUNG)
                    }
                    mine != round -> Unit
                    !shown || picture == null -> next()
                    else -> seen(mine, picture.undrawn())
                }
            }
        }
    }

    private fun seen(mine: Int, undrawn: Float) {
        if (undrawn == 0f) {
            when {
                phase == Phase.FIRST -> over = true
                phase == Phase.AGAIN -> end(Verdict.CHIP)
                pageSilent -> end(Verdict.ONCE)
                givenBack -> end(Verdict.KEEP)
                else -> {
                    turn(Phase.AGAIN, Verdict.AGAIN)
                    next()
                }
            }
            return
        }
        if (phase == Phase.TRYING) return next()
        await(PAGE_MS, side::ask) { answered, points ->
            if (mine != round) return@await
            when {
                !answered -> silent++
                LitPoints.inside(points, undrawn) -> lit++
                // Black as the page has it, as far as it says.
                else -> {
                    lit = 0
                    silent = 0
                }
            }
            if (phase == Phase.AGAIN) {
                if (lit >= SURE_AGAIN) return@await end(Verdict.KEEP)
            } else if (lit >= SURE || silent >= SURE) {
                pageSilent = lit < SURE
                turn(Phase.TRYING, Verdict.TRY)
            }
            next()
        }
    }

    private fun turn(to: Phase, v: Verdict) {
        phase = to
        looks = 0
        lit = 0
        silent = 0
        decided(v)
    }

    private fun end(v: Verdict) {
        over = true
        decided(v)
    }

    /**
     * `question` asked; `then(true, its answer)`, or `then(false, null)` once `ms` have gone by
     * without one, and `late` if one comes after that. The time is counted in short steps: Android
     * freezes an app out of sight, and a wait that went on meanwhile isn't an answer missing.
     */
    private fun <T> await(ms: Long, question: ((T?) -> Unit) -> Unit, late: () -> Unit = {}, then: (Boolean, T?) -> Unit) {
        var open = true
        var gone = false
        fun step(left: Long) {
            after(STEP_MS) {
                if (!open || over) return@after
                if (left > STEP_MS) return@after step(left - STEP_MS)
                open = false
                gone = true
                then(false, null)
            }
        }
        step(ms)
        question { a ->
            after(0) {
                if (gone) {
                    gone = false
                    late()
                } else if (open) {
                    open = false
                    if (!over) then(true, a)
                }
            }
        }
    }

    companion object {
        /** The waits before each look, once the page is shown: a page that is drawn is looked at once. */
        val LOOKS = longArrayOf(1500, 1500, 2000, 3000, 4000, 6000)

        /** Before it is: only whether the drawing thread answers. */
        val BEFORE = longArrayOf(3000, 3000, 5000)

        /** With the chip once more: the page is there to be drawn, so soon. */
        val ONCE_MORE = longArrayOf(1000, 1500, 1500)

        /** Looks that must all say so. */
        const val SURE = 3
        const val SURE_AGAIN = 2
        const val HIDDEN = 20
        const val STEP_MS = 250L
        const val PLACE_MS = 1500L
        const val PICTURE_MS = 5000L
        const val PAGE_MS = 4000L
    }
}

/**
 * How pages are drawn, as it is kept: with the graphics chip (as Android does), or without it.
 * MDM's own choice, and a person's No to it, hold for one version of the phone's WebView and
 * Android (`version`): an update may have mended the chip's drawing, so it gets a new chance. A
 * person's Yes stays until they change it.
 */
object DrawChoice {
    private const val HAND = "software"
    private const val AUTO = "auto:"
    private const val CHIP = "chip:"

    fun byHand(software: Boolean, version: String?): String = if (software) HAND else CHIP + version.orEmpty()
    fun found(version: String?): String = AUTO + version.orEmpty()

    /** Pages are drawn without the chip. `version` null: not known yet (WebView hasn't started), taken as the same. */
    fun software(kept: String?, version: String?): Boolean = kept == HAND || holds(kept, AUTO, version)

    /** MDM found it out by itself. */
    fun isFound(kept: String?, version: String?): Boolean = holds(kept, AUTO, version)

    /** Whether pages are looked at: not where they are drawn without the chip already, or a person said No. */
    fun looks(kept: String?, version: String?): Boolean = !software(kept, version) && !holds(kept, CHIP, version)

    /** A choice made before the version was known (Settings open with no page yet), now that it is; null: nothing to write. */
    fun completed(kept: String?, version: String): String? = if (kept == AUTO || kept == CHIP) kept + version else null

    private fun holds(kept: String?, how: String, version: String?) =
        kept != null && kept.startsWith(how) && (version == null || kept == how || kept == how + version)
}
