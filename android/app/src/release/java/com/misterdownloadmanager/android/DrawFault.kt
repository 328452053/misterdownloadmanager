package com.misterdownloadmanager.android

/** A release build has no such faults: a debug build's (src/debug) act as a phone that leaves pages black. */
internal object DrawFault {
    fun set(name: String) = Unit
    fun draw(view: PageView, canvas: android.graphics.Canvas) = Unit
    fun pictureSilent() = false
    fun pageSilent() = false
}
