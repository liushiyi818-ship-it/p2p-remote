package com.example.p2p_remote_flutter

import android.os.Bundle
import android.util.Log
import io.flutter.embedding.android.FlutterActivity

class MainActivity : FlutterActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        bindPrdeskJniEnv()
        super.onCreate(savedInstanceState)
    }

    private fun bindPrdeskJniEnv() {
        try {
            System.loadLibrary("pr_ffi")
            val rc = prdeskAndroidBindJniEnv()
            if (rc != 0) {
                Log.w(TAG, "prdesk Android JNIEnv bind failed: rc=$rc")
            }
        } catch (err: UnsatisfiedLinkError) {
            Log.w(TAG, "libpr_ffi.so unavailable; Android AudioTrack disabled", err)
        }
    }

    private external fun prdeskAndroidBindJniEnv(): Int

    companion object {
        private const val TAG = "MainActivity"
    }
}
