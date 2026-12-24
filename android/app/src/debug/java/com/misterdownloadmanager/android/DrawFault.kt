package com.misterdownloadmanager.android

import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.os.Build
import android.util.Log
import android.view.PixelCopy
import android.view.View

/**
 * A phone that leaves pages black (#2736), for tests on a machine that doesn't: `--es
 * …TEST_DOWNLOAD show:browser-fault-<name>` (MainActivity). In debug builds only: a release build
 * has src/release's empty one.
 *
 * - `black`: what the graphics chip draws of a page is pure black; without the chip it is the page.
 * - `strip`: the same, but white in the lowest fifth (#3694's third picture).
 * - `black-all`: black either way.
 * - `late`: a page's first frame with the chip comes 6 s late, and stays: a slow phone, not a broken one.
 * - `picture-silent`, `page-silent`: `black`, and the screen's picture or the page never answers.
 * - `hang`: Android's drawing thread stops for good at the next page drawn (Android 14 and later).
 */
internal object DrawFault {
    @Volatile
    private var fault = ""
    private var since = 0L
    private val white = Paint().apply { color = Color.WHITE }

    fun set(name: String) {
        Log.i(Browser.TAG, "test fault: $name")
        fault = if (name == "none") "" else name
        since = 0L
        BrowserTabs.all().forEach { it.web?.invalidate() }
    }

    fun draw(view: PageView, canvas: Canvas) {
        if (fault.isEmpty()) return
        if (!canvas.isHardwareAccelerated && fault != "black-all") return
        if (fault == "late") {
            val now = android.os.SystemClock.uptimeMillis()
            if (since == 0L) {
                since = now
                view.postInvalidateDelayed(LATE_MS)
            } else if (now - since >= LATE_MS) return
        }
        // The canvas moves with the page's scroll: the fault stays with the view.
        canvas.save()
        canvas.translate(view.scrollX.toFloat(), view.scrollY.toFloat())
        canvas.drawColor(Color.BLACK)
        if (fault == "strip") canvas.drawRect(0f, view.height * 0.8f, view.width.toFloat(), view.height.toFloat(), white)
        canvas.restore()
        if (fault == "hang") hang(view)
    }

    private const val LATE_MS = 6_000L

    fun pictureSilent() = fault == "picture-silent"
    fun pageSilent() = fault == "page-silent"

    /** The drawing thread itself runs an answer's executor (Android 14): one that never returns holds it as a hung driver does. */
    private fun hang(view: View) {
        if (Build.VERSION.SDK_INT < 34) return
        fault = "black"
        val bitmap = android.graphics.Bitmap.createBitmap(1, 1, android.graphics.Bitmap.Config.ARGB_8888)
        val request = PixelCopy.Request.Builder.ofWindow(view).setDestinationBitmap(bitmap).build()
        PixelCopy.request(request, { it.run() }) {
            Log.i(Browser.TAG, "test fault: the drawing thread (${Thread.currentThread().name}) hangs")
            while (true) Thread.sleep(60_000) // sleep-ok: the hang is the fault being tested
        }
    }
}
