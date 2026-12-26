package com.teamofsilicons.extend

import com.teamofsilicons.extend.config.Endpoints
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ServiceOriginTest {
    @Test fun everyInstallUsesTheOneBackendUnlessTheCarbonChoseAnother() {
        val default = "https://backend.extend.teamofsilicons.com"
        assertEquals(default, Endpoints.DEFAULT_BACKEND)
        for (saved in listOf(null, "", " ", "https://api.extend.teamofsilicons.com", "https://api.extend.teamofsilicons.com/", "$default/")) {
            assertEquals("saved: $saved", default, Endpoints.backend(saved))
        }
        assertEquals("https://chosen.example", Endpoints.backend(" https://chosen.example/ "))
    }

    @Test fun anotherExtendsWebsiteIsNotNamed() {
        assertEquals("extend.teamofsilicons.com", Endpoints.website(Endpoints.DEFAULT_BACKEND))
        assertEquals("your Extend website", Endpoints.website("https://chosen.example"))
    }

    @Test fun onlyHttpsLeavesThisDevice() {
        for (good in listOf("https://chosen.example", "https://chosen.example:8443/base", "http://10.0.2.2:8480", "http://localhost", "http://127.0.0.1:8480")) {
            assertTrue(good, Endpoints.isUsable(good))
        }
        for (bad in listOf("", "chosen.example", "https://", "ftp://chosen.example", "http://chosen.example", "http://192.168.1.20:8480", "http://localhost@evil.example", "http://localhost.evil.example")) {
            assertFalse(bad, Endpoints.isUsable(bad))
        }
    }
}
