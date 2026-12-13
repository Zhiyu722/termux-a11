package com.termux.terminal;

import java.util.Random;

public final class RustCsiParityTest extends TerminalTestCase {
    private final SgrReference reference = new SgrReference();

    private void compare(String parameters) {
        reference.apply(parameters);
        int split = parameters.length() / 2;
        enterString("\033[" + parameters.substring(0, split));
        enterString(parameters.substring(split) + "m");
        assertEquals(parameters, reference.mForeColor, mTerminal.mForeColor);
        assertEquals(parameters, reference.mBackColor, mTerminal.mBackColor);
        assertEquals(parameters, reference.mUnderlineColor, mTerminal.mUnderlineColor);
        assertEquals(parameters, reference.mEffect, mTerminal.mEffect);
    }

    public void testSplitAndMalformedSequences() {
        withTerminalSized(8, 2);
        for (String parameters : new String[]{"", "0;1;3;4:0;5;7;8;9", "4:3;31;104", "58;2;254;85;37",
                "38;5;258;48;5;259;38;2;1;2;3", "38;2;255;500;1", "48;2;34", "38;2", "1;;2;4:",
                "0;58:5:7;38:2:123:0:1", "999999999999999999;33", "31;4:0;59"}) compare(parameters);
        Random random = new Random(0x5a671);
        String[] tokens = {"", "0", "1", "2", "3", "4", "4:0", "4:2", "5", "8", "9", "22", "23", "24",
                "29", "38", "48", "58", "59", "38:5:32", "48;2;255;78;0", "31", "97", "256", "999999"};
        for (int trial = 0; trial < 1000; trial++) {
            StringBuilder parameters = new StringBuilder();
            for (int n = random.nextInt(42); n > 0; n--) {
                parameters.append(tokens[random.nextInt(tokens.length)]);
                if (n > 1) parameters.append(random.nextBoolean() ? ';' : ':');
            }
            compare(parameters.toString());
        }
    }
}
