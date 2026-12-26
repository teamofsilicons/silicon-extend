package com.teamofsilicons.extend

import android.content.Context
import android.content.ContextWrapper
import android.content.SharedPreferences
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import com.teamofsilicons.extend.config.Config
import com.teamofsilicons.extend.config.Endpoints
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import java.util.UUID

@RunWith(AndroidJUnit4::class)
class ServiceOriginTest {
    private fun isolated(): Context {
        val prefix = "origin-test-${UUID.randomUUID()}-"
        return object : ContextWrapper(InstrumentationRegistry.getInstrumentation().targetContext) {
            override fun getSharedPreferences(name: String, mode: Int): SharedPreferences =
                super.getSharedPreferences(prefix + name, mode)
        }
    }

    /** From before 1.2 (no address, or `backend.`) and from a fresh 1.2 install (`api.`). */
    @Test fun anUpdateKeepsThePairsAtTheOneBackend() {
        for (saved in listOf(null, "https://backend.extend.teamofsilicons.com", "https://api.extend.teamofsilicons.com")) {
            val ctx = isolated()
            val settings = ctx.getSharedPreferences("extend_config", Context.MODE_PRIVATE)
            settings.edit().putString("pair_ids", "saved-pair").putString("service_url", saved).commit()
            val vault = ctx.getSharedPreferences("extend_secrets", Context.MODE_PRIVATE)
            vault.edit().putString("credential", "opaque-encrypted-fixture").commit()
            val before = vault.all
            assertEquals("https://backend.extend.teamofsilicons.com", Config(ctx).serviceUrl)
            assertEquals(listOf("saved-pair"), Config(ctx).pairIds)
            assertEquals(before, vault.all)
        }
    }

    @Test fun aChosenBackendStays() {
        val ctx = isolated()
        assertEquals(Endpoints.DEFAULT_BACKEND, Config(ctx).serviceUrl)
        Config(ctx).serviceUrl = "https://chosen.example/"
        assertEquals("https://chosen.example", Config(ctx).serviceUrl)
        Config(ctx).resetServiceUrl()
        assertEquals(Endpoints.DEFAULT_BACKEND, Config(ctx).serviceUrl)
    }
}
