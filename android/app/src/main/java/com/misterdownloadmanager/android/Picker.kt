package com.misterdownloadmanager.android

import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Environment
import android.provider.DocumentsContract
import android.provider.OpenableColumns
import android.util.Log
import java.io.File
import java.util.concurrent.ArrayBlockingQueue
import java.util.concurrent.TimeUnit

/**
 * Android's pickers for the app's "..." buttons (`Platform.call("pick")`, crates/filedialog):
 * a folder (its tree turned into a path on the shared storage, which MDM writes to as it does
 * to Download; on a removable drive through the folder's grant, [Docs]) or a file to open
 * (copied into the cache, as MDM can't read another app's file by its path). Called from a
 * thread of the app's own, which waits here for the person's choice.
 */
object Picker {
    private const val REQUEST = 7301

    /** The answer the waiting thread takes: the picked address, or "" when cancelled. */
    @Volatile
    private var answer: ArrayBlockingQueue<String>? = null

    fun pick(activity: Activity, kind: String, start: String? = null): String? {
        if (kind == "time") return time(activity, start)
        val queue = ArrayBlockingQueue<String>(1)
        answer = queue
        activity.runOnUiThread {
            val intent = if (kind == "folder") {
                Intent(Intent.ACTION_OPEN_DOCUMENT_TREE)
            } else {
                Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).setType("*/*")
            }
            try {
                @Suppress("DEPRECATION")
                activity.startActivityForResult(intent, REQUEST)
            } catch (e: ActivityNotFoundException) {
                queue.offer("")
            }
        }
        // The person may take their time; an activity gone meanwhile never answers.
        val picked = queue.poll(30, TimeUnit.MINUTES).orEmpty()
        answer = null
        if (picked.isEmpty()) return null
        val uri = Uri.parse(picked)
        return if (kind == "folder") folderPath(uri)?.also { keep(activity, uri) } else copied(activity, uri)
    }

    /**
     * A folder picked on a removable drive: its grant kept across restarts, as MDM writes there
     * through it (Android refuses writing there by path, [Docs]). The phone's own storage is
     * written by path and needs none.
     */
    private fun keep(activity: Activity, tree: Uri) {
        if (!Docs.removable(tree)) return
        try {
            activity.contentResolver.takePersistableUriPermission(
                tree,
                Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION,
            )
        } catch (e: SecurityException) {
            Log.w("mdm", "folder grant not kept", e)
        }
    }

    /**
     * Android's time picker (its clock face, in the phone's 12 or 24 hours) from `start`
     * ("HH:MM"): "HH:MM" chosen, null when cancelled. The Scheduler's start and stop times.
     */
    private fun time(activity: Activity, start: String?): String? {
        val queue = ArrayBlockingQueue<String>(1)
        val h = start?.substringBefore(':')?.toIntOrNull() ?: 23
        val m = start?.substringAfter(':', "")?.toIntOrNull() ?: 0
        activity.runOnUiThread {
            // In 24 hours, as the queue's rows show times.
            val d = android.app.TimePickerDialog(
                activity,
                R.style.Theme_Mdm_TimePicker,
                { _, hour, minute -> queue.offer("%02d:%02d".format(hour, minute)) },
                h, m, true,
            )
            d.setOnDismissListener { queue.offer("") }
            d.show()
        }
        val picked = queue.poll(30, TimeUnit.MINUTES).orEmpty()
        return picked.ifEmpty { null }
    }

    /** The activity's result: true when it was the picker's. */
    fun result(requestCode: Int, resultCode: Int, data: Intent?): Boolean {
        if (requestCode != REQUEST) return false
        val picked = if (resultCode == Activity.RESULT_OK) data?.dataString.orEmpty() else ""
        answer?.offer(picked)
        return true
    }

    /**
     * A folder picked on the phone's storage (or a card, a USB drive): its path; null for another
     * provider's. A removable drive's is `/storage/<volume>/...`, which [Docs] maps back.
     */
    private fun folderPath(tree: Uri): String? {
        if (tree.authority != Docs.AUTHORITY) return null
        val id = DocumentsContract.getTreeDocumentId(tree)
        Docs.pathOf(id)?.let { return it }
        val inside = id.substringAfter(':', "")
        @Suppress("DEPRECATION")
        val root = Environment.getExternalStorageDirectory()
        return File(root, inside).path
    }

    /** A file picked to open, copied into the cache under its own name (16 MB at most). */
    private fun copied(activity: Activity, uri: Uri): String? = try {
        // The provider's name for it as a plain file name: never a path, nor . or ..
        val name = activity.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
            ?.use { if (it.moveToFirst()) it.getString(0) else null }
            ?.map { if (it == '/' || it == '\\' || it == '\u0000') '_' else it }?.joinToString("")
            ?.takeUnless { it.isBlank() || it == "." || it == ".." } ?: "picked"
        val dir = File(activity.cacheDir, "picked").apply { mkdirs() }
        val file = File(dir, name)
        if (copyAtMost(activity, uri, file, MAX_COPY)) file.path else null
    } catch (e: Exception) {
        Log.w("mdm", "picked file", e)
        null
    }

    /** At most this much of another app's file is copied for MDM to read (a .torrent, a list). */
    const val MAX_COPY = 16L shl 20

    /**
     * [uri]'s content into [file] when it holds 1 byte to [limit]: a bigger one is stopped at the
     * limit and deleted, never copied whole first. Whether it was copied.
     */
    fun copyAtMost(context: Context, uri: Uri, file: File, limit: Long): Boolean {
        var total = 0L
        val fits = context.contentResolver.openInputStream(uri)?.use { input ->
            file.outputStream().use { output ->
                val buf = ByteArray(64 * 1024)
                var within = true
                while (within) {
                    val n = input.read(buf)
                    if (n < 0) break
                    total += n
                    if (total > limit) within = false else output.write(buf, 0, n)
                }
                within
            }
        } ?: false
        if (!fits || total == 0L) {
            file.delete()
            return false
        }
        return true
    }
}
