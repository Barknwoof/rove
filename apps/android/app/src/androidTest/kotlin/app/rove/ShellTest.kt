package app.rove

import android.content.pm.ApplicationInfo
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.test.ext.junit.runners.AndroidJUnit4
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.xmlpull.v1.XmlPullParser

@RunWith(AndroidJUnit4::class)
class ShellTest {
    @get:Rule
    val compose = createAndroidComposeRule<MainActivity>()

    /** Needs a phone, where the sections are behind the menu button. */
    @Test
    fun aboutShowsTheVersionOfTheCore() {
        val activity = compose.activity
        compose.onNodeWithContentDescription(activity.getString(R.string.open_sections)).performClick()
        compose.onNodeWithText(activity.getString(R.string.section_about)).performScrollTo().performClick()
        val version = activity.getString(R.string.about_version, BuildConfig.VERSION_NAME)
        // Only the open core gives this line. A core that could not open leaves it out.
        val format = activity.getString(R.string.about_library_format, 0L).substringBefore('0')
        compose.waitUntil(timeoutMillis = 20_000) {
            compose.onAllNodesWithText(format, substring = true).fetchSemanticsNodes().isNotEmpty()
        }
        compose.onNodeWithText(version).assertExists()
    }

    @Test
    fun androidMakesNoBackupAndNoTransferOfTheApp() {
        val activity = compose.activity
        assertEquals(0, activity.applicationInfo.flags and ApplicationInfo.FLAG_ALLOW_BACKUP)
        // Since Android 12 the rules decide about a transfer to a new device, whatever the flag says.
        val excluded = mutableSetOf<Pair<String, String>>()
        activity.resources.getXml(R.xml.data_extraction_rules).use { rules ->
            var part = ""
            while (rules.next() != XmlPullParser.END_DOCUMENT) {
                if (rules.eventType != XmlPullParser.START_TAG) continue
                when (rules.name) {
                    "exclude" -> excluded += part to rules.getAttributeValue(null, "domain")
                    else -> part = rules.name
                }
            }
        }
        for (part in listOf("cloud-backup", "device-transfer")) {
            for (domain in listOf("root", "file", "database", "sharedpref", "external")) {
                assertTrue("$part $domain", part to domain in excluded)
            }
        }
    }
}
