package com.misterdownloadmanager.android

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.app.job.JobInfo
import android.app.job.JobParameters
import android.app.job.JobScheduler
import android.app.job.JobService
import android.content.BroadcastReceiver
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import android.os.SystemClock
import android.util.Log
import androidx.annotation.RequiresApi
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import org.json.JSONObject

/**
 * What keeps the app running while downloads go on with it in the background, and its
 * notification ("2 downloading, 1.25 MB/sec", Stop All).
 *
 * Android 14 and later: a user-initiated data transfer job ([TransferJob]), what Android gives
 * a download the user started, with no time limit while it transfers (a data sync service gets 6
 * hours a day from Android 15). Older: a foreground service of the data sync type
 * ([TransferService]), which has no limit there.
 *
 * The app keeps this running from its first download to its last (crates/app `keep_awake`), and
 * the notifications' own thread in libmdm.so tells it how they go once a second, whether the
 * app draws or not (crates/app/src/android/notices.rs).
 */
object Transfers {
    const val CHANNEL = "downloads"

    /** Finished and failed downloads: heard (the default importance), unlike the progress. */
    const val CHANNEL_DONE = "finished"

    /** The ongoing notification's id; the downloads' own are above it ([Notices]). */
    const val ONGOING_ID = 1

    private const val JOB_ID = 1

    /** Whether the app wants it running (between its keepAwake(why) and keepAwake(null)). */
    @Volatile
    var wanted = false
        private set

    /** What the ongoing notification says, and its Stop All's label (in the app's language). */
    @Volatile
    private var line: String? = null

    @Volatile
    private var stopLabel: String? = null

    /** Whether [line] is the Scheduler's alarm's waiting line, which the app's own replaces. */
    @Volatile
    private var waits = false

    fun channels(context: Context) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return
        val manager = context.getSystemService(NotificationManager::class.java)
        manager.createNotificationChannel(
            NotificationChannel(CHANNEL, context.getString(R.string.app_name), NotificationManager.IMPORTANCE_LOW),
        )
        manager.createNotificationChannel(
            NotificationChannel(CHANNEL_DONE, context.getString(R.string.channel_done), NotificationManager.IMPORTANCE_DEFAULT),
        )
    }

    /** Downloads run: keep the app running (`why` is the app's reason, for the log). */
    fun start(context: Context, why: String) {
        if (line == null || waits) line = why
        waits = false
        wanted = true
        try {
            if (TransferService.keeps()) {
                // The service the Scheduler's alarm started keeps them (#2515): Android lets no
                // transfer job start from the background, and two notifications would say one
                // thing. Its notification now says what runs, no longer what it waited for.
                context.getSystemService(NotificationManager::class.java)
                    ?.notify(ONGOING_ID, ongoing(context))
                return
            } else if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
                schedule(context)
            } else {
                TransferService.begin(context, null)
            }
        } catch (e: Exception) {
            // Asked while Android doesn't allow it (the app not in front): the downloads go on
            // while the process does.
            Log.w("mdm", "downloads not kept running in the background", e)
        }
    }

    /** No download runs any more: the job or service ends, and its notification with it. */
    fun stop(context: Context) {
        wanted = false
        line = null
        waits = false
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            TransferJob.finish()
            context.getSystemService(JobScheduler::class.java)?.cancel(JOB_ID)
        }
        // Android 13 and older's service, or the one the Scheduler's alarm started (any version).
        TransferService.end(context)
    }

    /** The Scheduler's alarm's service, before the queue starts: what it waits for. */
    fun waiting(context: Context) {
        if (wanted) return
        line = Alarms.waitingLine(context)
        waits = true
    }

    /** How the downloads go, in the ongoing notification while it shows. */
    fun status(context: Context, text: String, stop: String) {
        line = text
        waits = false
        stopLabel = stop
        if (!wanted) return
        context.getSystemService(NotificationManager::class.java)
            ?.notify(ONGOING_ID, ongoing(context))
    }

    @RequiresApi(Build.VERSION_CODES.UPSIDE_DOWN_CAKE)
    private fun schedule(context: Context) {
        val jobs = context.getSystemService(JobScheduler::class.java) ?: return
        if (jobs.getPendingJob(JOB_ID) != null) return
        val job = JobInfo.Builder(JOB_ID, ComponentName(context, TransferJob::class.java))
            .setUserInitiated(true)
            // A transfer job must say what network it needs: any; MDM's downloads wait for one
            // themselves.
            .setRequiredNetworkType(JobInfo.NETWORK_TYPE_ANY)
            .build()
        jobs.schedule(job)
    }

    /** The ongoing notification: how the downloads go, a tap opens the app, Stop All. */
    fun ongoing(context: Context): Notification {
        val builder = NotificationCompat.Builder(context, CHANNEL)
            .setSmallIcon(R.drawable.ic_stat_download)
            .setContentTitle(context.getString(R.string.app_name))
            .setContentText(line ?: context.getString(R.string.app_name))
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setSilent(true)
            // The downloads' own notifications are its group: one entry in the shade.
            .setGroup(Notices.GROUP)
            .setGroupSummary(true)
            .setContentIntent(Notices.openApp(context))
        stopLabel?.let { builder.addAction(0, it, StopReceiver.stopAll(context)) }
        return builder.build()
    }
}

/**
 * Android 14 and later: the user-initiated data transfer job that keeps the app running while its
 * downloads go on ([Transfers]). It runs until the app says the downloads are over; stopped by
 * the system meanwhile (the network gone, the user stopping the app in its task manager), it asks
 * to run again while they aren't.
 */
@RequiresApi(Build.VERSION_CODES.UPSIDE_DOWN_CAKE)
class TransferJob : JobService() {
    override fun onStartJob(params: JobParameters): Boolean {
        if (!Transfers.wanted) return false
        setNotification(params, Transfers.ONGOING_ID, Transfers.ongoing(this), JOB_END_NOTIFICATION_POLICY_REMOVE)
        running = this to params
        return true
    }

    override fun onStopJob(params: JobParameters): Boolean {
        running = null
        return Transfers.wanted
    }

    companion object {
        @Volatile
        private var running: Pair<TransferJob, JobParameters>? = null

        /** The downloads are over: the job ends. */
        fun finish() {
            running?.let { (job, params) -> job.jobFinished(params, false) }
            running = null
        }
    }
}

/**
 * The foreground service, of the data sync type, that keeps the app running while its downloads
 * go on ([Transfers]): on Android 13 and older for every download (Android 14 and later run
 * [TransferJob] instead), and on every version for a queue the Scheduler's alarm starts with MDM
 * closed or in the background ([Alarms], #2515): Android lets an app that may set exact alarms
 * start one from its alarm, and no transfer job. It then waits for the start, the queue's
 * downloads go on in it, and it ends with them. Android 15 and later give a data sync service 6
 * hours a day: past them it ends ([onTimeout]), and the downloads go on when MDM is opened.
 */
class TransferService : Service() {
    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val alarm = intent?.action == Alarms.ACTION_ALARM
        if (alarm) Transfers.waiting(this)
        try {
            ServiceCompat.startForeground(
                this, Transfers.ONGOING_ID, Transfers.ongoing(this),
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC else 0,
            )
            foreground = true
            starts.arrived()
        } catch (e: Exception) {
            starts.arrived()
            Log.w("mdm", "foreground refused", e)
            if (alarm) Alarms.dueNotice(this)
            stopSelf()
            return START_NOT_STICKY
        }
        if (alarm) {
            Alarms.inService(this)
        } else {
            endIfOver(this, startId)
        }
        return START_NOT_STICKY
    }

    /** Android 15 and later: the day's time for data sync is spent; the service must end. */
    override fun onTimeout(startId: Int, fgsType: Int) {
        Log.w("mdm", "Android ended the downloads' service (its daily time for data sync is spent)")
        foreground = false
        stopSelf()
    }

    override fun onDestroy() {
        foreground = false
        Alarms.letSleep()
        super.onDestroy()
    }

    companion object {
        /** In the foreground now ([keeps]). */
        @Volatile
        private var foreground = false

        private val starts = ServiceStarts()

        /** Ask Android to start it ([action]: the Scheduler's alarm's, or none); throws when refused. */
        @Synchronized
        fun begin(context: Context, action: String?) {
            starts.asked()
            try {
                // None: Android dropped it without a word (battery use set to Restricted).
                context.startForegroundService(
                    Intent(context, TransferService::class.java).setAction(action),
                ) ?: throw IllegalStateException("Android dropped the service's start")
            } catch (e: Exception) {
                starts.refused()
                throw e
            }
        }

        /**
         * End it. Never while a start is on its way: Android closes the whole app when a service
         * asked for in the foreground is stopped before it got there (a download over in a moment).
         * That start then ends by itself, once it has come ([onStartCommand]).
         */
        @Synchronized
        fun end(context: Context) {
            if (starts.onTheWay) return
            foreground = false
            context.stopService(Intent(context, TransferService::class.java))
        }

        /** In the foreground now, and staying: the downloads are kept by it ([Transfers.start]). */
        @Synchronized
        fun keeps() = foreground

        /**
         * The downloads were over before Android started it ([end] left it to this). In one step
         * with [keeps]: a download starting now either keeps it or asks for its own.
         */
        @Synchronized
        private fun endIfOver(service: TransferService, startId: Int) {
            if (!Transfers.wanted && service.stopSelfResult(startId)) foreground = false
        }
    }
}

/** The starts of [TransferService] asked of Android that haven't come to it yet. */
class ServiceStarts {
    private var asked = 0

    /** A start is on its way: the service may not be stopped. */
    val onTheWay: Boolean
        @Synchronized get() = asked > 0

    @Synchronized
    fun asked() {
        asked++
    }

    /** Android refused the last one asked: it won't come. */
    fun refused() = arrived()

    /** One came, and is in the foreground. Never below none: Android may start the service again by itself. */
    @Synchronized
    fun arrived() {
        if (asked > 0) asked--
    }
}

/**
 * The notifications' Stop and Stop All, to libmdm.so, which stops the downloads at once, the app
 * in front or not (crates/app/src/android/notices.rs). Not exported: only the app's own
 * notifications reach it.
 */
class StopReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        try {
            when (intent.action) {
                ACTION_STOP_ALL -> nativeStopAll()
                ACTION_STOP -> intent.getLongExtra(EXTRA_ID, -1).takeIf { it >= 0 }?.let { nativeStop(it) }
                ACTION_RESUME -> intent.getLongExtra(EXTRA_ID, -1).takeIf { it >= 0 }?.let { nativeResume(it) }
                ACTION_CANCEL -> intent.getLongExtra(EXTRA_ID, -1).takeIf { it >= 0 }?.let { nativeCancel(it) }
            }
        } catch (e: UnsatisfiedLinkError) {
            // A notification left from a process that has ended (libmdm.so isn't loaded in
            // this one): nothing runs any more, so it goes.
            context.getSystemService(NotificationManager::class.java)?.cancelAll()
        }
    }

    private external fun nativeStopAll()

    private external fun nativeStop(id: Long)

    private external fun nativeResume(id: Long)

    private external fun nativeCancel(id: Long)

    companion object {
        private const val ACTION_STOP_ALL = "com.misterdownloadmanager.android.STOP_ALL"
        private const val ACTION_STOP = "com.misterdownloadmanager.android.STOP"
        private const val ACTION_RESUME = "com.misterdownloadmanager.android.RESUME"
        private const val ACTION_CANCEL = "com.misterdownloadmanager.android.CANCEL"
        private const val EXTRA_ID = "id"

        fun stopAll(context: Context): PendingIntent = PendingIntent.getBroadcast(
            context, 0,
            Intent(context, StopReceiver::class.java).setAction(ACTION_STOP_ALL),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )

        fun stop(context: Context, id: Long, code: Int): PendingIntent = PendingIntent.getBroadcast(
            context, code,
            Intent(context, StopReceiver::class.java).setAction(ACTION_STOP).putExtra(EXTRA_ID, id),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )

        fun cancel(context: Context, id: Long, code: Int): PendingIntent = PendingIntent.getBroadcast(
            context, code + 500_000,
            Intent(context, StopReceiver::class.java).setAction(ACTION_CANCEL).putExtra(EXTRA_ID, id),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )

        fun resume(context: Context, id: Long, code: Int): PendingIntent = PendingIntent.getBroadcast(
            context, code,
            Intent(context, StopReceiver::class.java).setAction(ACTION_RESUME).putExtra(EXTRA_ID, id),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
    }
}

/**
 * Each download's own notification (`Platform.call("downloads")`, from libmdm.so's notifications
 * thread): one per running download (its name, a progress bar, its figures, Stop; a tap opens the
 * app), and a "Download complete" one with Open for each that completes. A download that stops
 * loses its notification.
 */
object Notices {
    /** Notification ids: the downloads' ids above the ongoing one's. */
    private const val BASE = 1000

    /**
     * A finished, failed or damaged download's own id, apart from its running one: Android drops
     * an app's notification *updates* past about five a second ("Shedding" in logcat), and with
     * several downloads running their progress alone reaches that, so a "Download complete" posted
     * as an update of the running notification could be lost (a queue's file finished with no
     * notice). A new notification isn't shed.
     */
    private const val END_BASE = 2_000_000

    /** A running download's progress is posted again at most this often (the same limit). */
    private const val PROGRESS_EVERY_MS = 1_500L

    private fun runId(download: Long) = BASE + (download % 1_000_000).toInt()

    private fun endId(download: Long) = END_BASE + (download % 1_000_000).toInt()

    const val GROUP = "com.misterdownloadmanager.android.DOWNLOADS"

    /**
     * Several downloads completed at once (a batch, a queue): their notifications are a group
     * under one that names how many, and only that one is heard (#2481). Android mutes an app
     * that sounds several times in a row, so they used to come silent.
     */
    private const val GROUP_DONE = "com.misterdownloadmanager.android.DONE"
    private const val DONE_SUMMARY_ID = END_BASE - 1

    /** The running downloads shown now, to take away those that stop. */
    private val shown = mutableSetOf<Int>()

    /** When each running download's notification was last posted. */
    private val posted = mutableMapOf<Int, Long>()

    fun openApp(context: Context): PendingIntent = PendingIntent.getActivity(
        context, 0,
        Intent(context, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP),
        PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
    )

    /**
     * The running downloads' notifications and the ongoing one taken away: as the app's process
     * ends, and at a start for those an ended process left (they are ongoing: on Android 13 and
     * older they can't be swiped away, and a new process knows nothing of them). The completed
     * downloads' notifications stay.
     */
    @Synchronized
    fun clearRunning(context: Context) {
        val manager = context.getSystemService(NotificationManager::class.java) ?: return
        manager.cancel(Transfers.ONGOING_ID)
        try {
            for (n in manager.activeNotifications) {
                if (n.id >= BASE && (n.notification.flags and Notification.FLAG_ONGOING_EVENT) != 0) {
                    manager.cancel(n.id)
                }
            }
        } catch (e: Exception) {
            Log.w("mdm", "the downloads' notifications", e)
        }
        shown.clear()
        posted.clear()
    }

    @Synchronized
    fun update(context: Context, json: String) {
        val words = JSONObject(json)
        val manager = context.getSystemService(NotificationManager::class.java) ?: return
        val open = openApp(context)
        // Downloads taken off the list: their notifications go.
        words.optJSONArray("gone")?.let { gone ->
            for (i in 0 until gone.length()) {
                manager.cancel(runId(gone.getLong(i)))
                manager.cancel(endId(gone.getLong(i)))
            }
        }
        // A finished archive found damaged: its "complete" says so instead.
        words.optJSONArray("damaged")?.let { damaged ->
            for (i in 0 until damaged.length()) {
                val d = damaged.getJSONObject(i)
                val run = runId(d.getLong("id"))
                // No longer a running one: the next update mustn't take it away as one.
                shown.remove(run)
                posted.remove(run)
                manager.cancel(run)
                manager.notify(
                    endId(d.getLong("id")),
                    NotificationCompat.Builder(context, Transfers.CHANNEL_DONE)
                        .setSmallIcon(R.drawable.ic_stat_download)
                        .setContentTitle(words.getString("damaged_title"))
                        .setContentText(d.getString("name"))
                        .setAutoCancel(true)
                        .setContentIntent(open)
                        .build(),
                )
            }
        }
        val running = words.optJSONArray("running") ?: return
        val now = mutableSetOf<Int>()
        for (i in 0 until running.length()) {
            val d = running.getJSONObject(i)
            val download = d.getLong("id")
            val id = runId(download)
            now += id
            val at = SystemClock.elapsedRealtime()
            val last = posted[id]
            if (id in shown && last != null && at - last < PROGRESS_EVERY_MS) continue
            posted[id] = at
            val percent = if (d.isNull("percent")) -1 else d.getInt("percent")
            val builder = NotificationCompat.Builder(context, Transfers.CHANNEL)
                .setSmallIcon(R.drawable.ic_stat_download)
                .setContentTitle(d.getString("name"))
                .setContentText(d.getString("line"))
                .setOngoing(true)
                .setOnlyAlertOnce(true)
                .setSilent(true)
                .setGroup(GROUP)
                .setContentIntent(open)
                .setProgress(100, percent.coerceAtLeast(0), percent < 0)
                .addAction(0, words.getString("stop"), StopReceiver.stop(context, download, id))
                .addAction(0, words.getString("cancel"), StopReceiver.cancel(context, download, id))
            manager.notify(id, builder.build())
        }
        for (gone in shown - now) {
            manager.cancel(gone)
            posted.remove(gone)
        }
        shown.clear()
        shown += now
        val done = words.getJSONArray("done")
        val many = done.length() > 1
        for (i in 0 until done.length()) {
            val d = done.getJSONObject(i)
            val id = endId(d.getLong("id"))
            manager.cancel(runId(d.getLong("id")))
            val builder = NotificationCompat.Builder(context, Transfers.CHANNEL_DONE)
                .setSmallIcon(R.drawable.ic_stat_download)
                .setContentTitle(words.getString("complete"))
                .setContentText(d.getString("name"))
                .setSubText(d.getString("line"))
                .setAutoCancel(true)
                .setContentIntent(open)
            if (many) {
                builder.setGroup(GROUP_DONE).setGroupAlertBehavior(NotificationCompat.GROUP_ALERT_SUMMARY)
            }
            Opener.viewIntent(context, d.getString("path"))?.let { view ->
                builder.addAction(
                    0, words.getString("open"),
                    PendingIntent.getActivity(
                        context, id, view,
                        PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
                    ),
                )
            }
            manager.notify(id, builder.build())
        }
        if (many) {
            val names = NotificationCompat.InboxStyle()
            for (i in 0 until done.length()) names.addLine(done.getJSONObject(i).getString("name"))
            manager.notify(
                DONE_SUMMARY_ID,
                NotificationCompat.Builder(context, Transfers.CHANNEL_DONE)
                    .setSmallIcon(R.drawable.ic_stat_download)
                    .setContentTitle(words.getString("complete_many"))
                    .setStyle(names)
                    .setGroup(GROUP_DONE)
                    .setGroupSummary(true)
                    .setGroupAlertBehavior(NotificationCompat.GROUP_ALERT_SUMMARY)
                    .setAutoCancel(true)
                    .setContentIntent(open)
                    .build(),
            )
        }
        // Failed: said, heard; a tap opens the app (Retry is on its row).
        words.optJSONArray("failed")?.let { failed ->
            for (i in 0 until failed.length()) {
                val d = failed.getJSONObject(i)
                val id = endId(d.getLong("id"))
                manager.cancel(runId(d.getLong("id")))
                manager.notify(
                    id,
                    NotificationCompat.Builder(context, Transfers.CHANNEL_DONE)
                        .setSmallIcon(R.drawable.ic_stat_download)
                        .setContentTitle(words.getString("failed_title"))
                        .setContentText(d.getString("name"))
                        .setSubText(words.getString("retry_hint"))
                        .setAutoCancel(true)
                        .setContentIntent(open)
                        .build(),
                )
            }
        }
        // Paused: the same notification stays, quiet, with Resume.
        words.optJSONArray("paused")?.let { paused ->
            for (i in 0 until paused.length()) {
                val d = paused.getJSONObject(i)
                val download = d.getLong("id")
                val id = runId(download)
                val percent = if (d.isNull("percent")) -1 else d.getInt("percent")
                val builder = NotificationCompat.Builder(context, Transfers.CHANNEL)
                    .setSmallIcon(R.drawable.ic_stat_download)
                    .setContentTitle(d.getString("name"))
                    .setContentText(listOf(words.getString("paused_title"), d.getString("line")).filter { it.isNotEmpty() }.joinToString("  ·  "))
                    .setSilent(true)
                    .setGroup(GROUP)
                    .setContentIntent(open)
                    .addAction(0, words.getString("resume"), StopReceiver.resume(context, download, id))
                if (percent >= 0) builder.setProgress(100, percent, false)
                manager.notify(id, builder.build())
            }
        }
    }
}
