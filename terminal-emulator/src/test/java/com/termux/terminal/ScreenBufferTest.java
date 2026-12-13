package com.termux.terminal;

public class ScreenBufferTest extends TerminalTestCase {

	public void testBasics() {
		TerminalBuffer screen = new TerminalBuffer(5, 3, 3);
		assertEquals("", screen.getTranscriptText());
		screen.setChar(0, 0, 'a', 0);
		assertEquals("a", screen.getTranscriptText());
		screen.setChar(0, 0, 'b', 0);
		assertEquals("b", screen.getTranscriptText());
		screen.setChar(2, 0, 'c', 0);
		assertEquals("b c", screen.getTranscriptText());
		screen.setChar(2, 2, 'f', 0);
		assertEquals("b c\n\n  f", screen.getTranscriptText());
		screen.blockSet(0, 0, 2, 2, 'X', 0);
	}

	public void testBlockSet() {
		TerminalBuffer screen = new TerminalBuffer(5, 3, 3);
		screen.blockSet(0, 0, 2, 2, 'X', 0);
		assertEquals("XX\nXX", screen.getTranscriptText());
		screen.blockSet(1, 1, 2, 2, 'Y', 0);
		assertEquals("XX\nXYY\n YY", screen.getTranscriptText());
	}

	public void testGetSelectedText() {
		withTerminalSized(5, 3).enterString("ABCDEFGHIJ").assertLinesAre("ABCDE", "FGHIJ", "     ");
		assertEquals("AB", mTerminal.getSelectedText(0, 0, 1, 0));
		assertEquals("BC", mTerminal.getSelectedText(1, 0, 2, 0));
		assertEquals("CDE", mTerminal.getSelectedText(2, 0, 4, 0));
		assertEquals("FG", mTerminal.getSelectedText(0, 1, 1, 1));
		assertEquals("GH", mTerminal.getSelectedText(1, 1, 2, 1));
		assertEquals("HIJ", mTerminal.getSelectedText(2, 1, 4, 1));

		assertEquals("ABCDEFG", mTerminal.getSelectedText(0, 0, 1, 1));
		withTerminalSized(5, 3).enterString("ABCDE\r\nFGHIJ").assertLinesAre("ABCDE", "FGHIJ", "     ");
		assertEquals("ABCDE\nFG", mTerminal.getSelectedText(0, 0, 1, 1));
	}

	public void testGetSelectedTextJoinFullLines() {
		withTerminalSized(5, 3).enterString("ABCDE\r\nFG");
		assertEquals("ABCDEFG", mTerminal.getScreen().getSelectedText(0, 0, 1, 1, true, true));

		withTerminalSized(5, 3).enterString("ABC\r\nFG");
		assertEquals("ABC\nFG", mTerminal.getScreen().getSelectedText(0, 0, 1, 1, true, true));
	}

	public void testGetWordAtLocation() {
		withTerminalSized(5, 3).enterString("ABCDEFGHIJ\r\nKLMNO");
		assertEquals("ABCDEFGHIJKLMNO", mTerminal.getScreen().getWordAtLocation(0, 0));
		assertEquals("ABCDEFGHIJKLMNO", mTerminal.getScreen().getWordAtLocation(4, 1));
		assertEquals("ABCDEFGHIJKLMNO", mTerminal.getScreen().getWordAtLocation(4, 2));

		withTerminalSized(5, 3).enterString("ABC DEF GHI ");
		assertEquals("ABC", mTerminal.getScreen().getWordAtLocation(0, 0));
		assertEquals("", mTerminal.getScreen().getWordAtLocation(3, 0));
		assertEquals("DEF", mTerminal.getScreen().getWordAtLocation(4, 0));
		assertEquals("DEF", mTerminal.getScreen().getWordAtLocation(0, 1));
		assertEquals("DEF", mTerminal.getScreen().getWordAtLocation(1, 1));
		assertEquals("GHI", mTerminal.getScreen().getWordAtLocation(0, 2));
		assertEquals("", mTerminal.getScreen().getWordAtLocation(1, 2));
		assertEquals("", mTerminal.getScreen().getWordAtLocation(2, 2));
	}

    public void testWordSelectionByDisplayColumn() {
        withTerminalSized(8, 3).enterString("中文 abcdef e\u0301z");
        TerminalBuffer buffer = mTerminal.getScreen();
        assertEquals("中文", buffer.getWordAtLocation(0, 0));
        assertEquals("中文", buffer.getWordAtLocation(3, 0));
        assertEquals("", buffer.getWordAtLocation(4, 0));
        assertEquals("abcdef", buffer.getWordAtLocation(5, 0));
        assertEquals("abcdef", buffer.getWordAtLocation(2, 1));
        assertEquals("e\u0301z", buffer.getWordAtLocation(5, 1));
        assertEquals("", buffer.getWordAtLocation(6, 1));
        assertEquals("中", buffer.getSelectedText(1, 0, 1, 0));
    }

    public void testClosingAndReusingSessions() {
        TerminalBuffer first = new TerminalBuffer(8, 5, 3);
        long stale = first.handle;
        first.close();
        first.close();
        try (TerminalBuffer second = new TerminalBuffer(8, 5, 3)) {
            assertFalse(JNI.screenSet(stale, 0, 0, 'X', 0));
            assertEquals("", second.getTranscriptText());
        }
    }

    public void testOverlappingStylesAndLongCombiningSequence() {
        withTerminalSized(8, 2).enterString("\033[31ma\033[32mb\033[33mc");
        TerminalBuffer screen = mTerminal.getScreen();
        screen.blockCopy(0, 0, 3, 1, 1, 0);
        assertEquals("aabc", screen.getTranscriptText());
        for (int i = 1; i <= 3; i++) assertEquals(i, TextStyle.decodeForeColor(screen.getStyleAt(0, i)));
        for (int i = 0; i < 12; i++) screen.setChar(1, 0, 0x301, 0);
        assertEquals(20, screen.getLine(0).getSpaceUsed());
        screen.blockSet(0, 0, 8, 1, ' ', TextStyle.NORMAL);
        assertEquals(8, screen.getLine(0).getSpaceUsed());
    }
}
