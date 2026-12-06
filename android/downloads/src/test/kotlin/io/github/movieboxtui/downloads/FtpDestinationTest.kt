package io.github.movieboxtui.downloads

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File
import java.nio.file.Files

/** FTP names come from the server, so they must never place files outside the download root. */
class FtpDestinationTest {
    private val root = Files.createTempDirectory("dl").toFile()

    private fun dest(server: String, remote: String) = DownloadWorker.ftpDestination(root, server, remote)

    private fun assertInsideRoot(file: File) {
        val base = File(root, "FTP").canonicalPath + File.separator
        assertTrue("${file.canonicalPath} escapes $base", file.canonicalPath.startsWith(base))
    }

    @Test
    fun usesServerFolderAndRemoteFileName() {
        val file = dest("Home NAS", "/Movies/Dune (2021)/Dune.2021.1080p.mkv")
        assertEquals(File(File(File(root, "FTP"), "Home NAS"), "Dune.2021.1080p.mkv"), file)
    }

    @Test
    fun traversalAndSeparatorsCannotEscapeTheRoot() {
        listOf(
            "../../etc" to "/a/../../../etc/passwd",
            ".." to "..",
            "../.." to "/..",
            "a/b\\c" to "C:\\Windows\\evil.exe",
            "srv" to "/dir/..\\..\\x",
            "srv" to "/movies/.",
        ).forEach { (server, remote) -> assertInsideRoot(dest(server, remote)) }
    }

    @Test
    fun reservedAndControlCharactersAreReplaced() {
        val file = dest("srv", "/x/what?<is>:this|\u0007.mp4")
        assertEquals("what__is__this__.mp4", file.name)
        assertEquals("file", dest("srv", "/x/...").name)
        assertEquals("file", dest("srv", "/").name)
        val long = dest("srv", "/" + "a".repeat(300) + ".mkv").name
        assertEquals(120, long.length)
        assertTrue("extension kept: $long", long.endsWith("a.mkv"))
    }
}
