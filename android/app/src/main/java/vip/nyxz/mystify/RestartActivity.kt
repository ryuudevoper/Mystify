package vip.nyxz.mystify

import android.app.Activity
import android.content.Intent
import android.os.Bundle
import android.os.Process

/**
 * Starts the app anew. It runs in a process of its own, because the program inside the other one can
 * only have one window in its life, and that was closed while the music went on.
 */
class RestartActivity : Activity() {
    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        Process.killProcess(intent.getIntExtra("process", 0))
        startActivity(Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TASK))
        finish()
        Runtime.getRuntime().exit(0)
    }
}
