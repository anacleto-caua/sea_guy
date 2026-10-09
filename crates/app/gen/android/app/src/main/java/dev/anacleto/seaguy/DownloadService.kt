package dev.anacleto.seaguy

import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import androidx.core.app.NotificationCompat

/**
 * Keeps the process alive while torrents are downloading, with an ongoing
 * notification. It only runs while a download is active (the app stops it
 * otherwise), and "Stop everything" ends the whole process: the kill switch.
 */
class DownloadService : Service() {
    companion object {
        const val CHANNEL = "downloads"
        const val NOTIFICATION_ID = 1
        const val ACTION_STOP_ALL = "dev.anacleto.seaguy.STOP_ALL"
        const val EXTRA_TEXT = "text"
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == ACTION_STOP_ALL) {
            stopForeground(STOP_FOREGROUND_REMOVE)
            stopSelf()
            // Torrents, DHT, everything lives in this process. Ending it stops all of it.
            android.os.Process.killProcess(android.os.Process.myPid())
            return START_NOT_STICKY
        }

        ensureChannel()
        val stopAll = PendingIntent.getService(
            this, 0,
            Intent(this, DownloadService::class.java).setAction(ACTION_STOP_ALL),
            PendingIntent.FLAG_IMMUTABLE,
        )
        val open = packageManager.getLaunchIntentForPackage(packageName)?.let {
            PendingIntent.getActivity(this, 1, it, PendingIntent.FLAG_IMMUTABLE)
        }
        val notification = NotificationCompat.Builder(this, CHANNEL)
            .setSmallIcon(android.R.drawable.stat_sys_download)
            .setContentTitle("sea_guy is downloading")
            .setContentText(intent?.getStringExtra(EXTRA_TEXT) ?: "")
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setContentIntent(open)
            .addAction(0, "Stop everything", stopAll)
            .build()

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            startForeground(NOTIFICATION_ID, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC)
        } else {
            startForeground(NOTIFICATION_ID, notification)
        }
        // If Android kills us anyway, don't come back on our own.
        return START_NOT_STICKY
    }

    private fun ensureChannel() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return
        val nm = getSystemService(NotificationManager::class.java)
        if (nm.getNotificationChannel(CHANNEL) == null) {
            nm.createNotificationChannel(
                NotificationChannel(CHANNEL, "Downloads", NotificationManager.IMPORTANCE_LOW),
            )
        }
    }
}
