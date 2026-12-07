pub const BASELINE: &str = "Bun 1.4.5; f01737183274778a2845e57c3a7043597e8eb6c4";
pub const CASES: &[(&str, &[&str])] = &[
    ("PROGRAM Main\nVAR\na,b : Motor;\nEND_VAR\nRun();\nEND_PROGRAM\n", &[
        "mask\u{1f}PROGRAM Main\nVAR\na,b : Motor;\nEND_VAR\nRun();\nEND_PROGRAM\n",
        "strip\u{1f}PROGRAM Main\nVAR\na,b : Motor;\nEND_VAR\nRun();\nEND_PROGRAM\n",
        "scope\u{1f}Main",
        "group\u{1f}VAR",
        "var\u{1f}a\u{1f}Motor\u{1f}3\u{1f}Motor",
        "var\u{1f}b\u{1f}Motor\u{1f}3\u{1f}Motor",
        "end\u{1f}Main\u{1f}6",
        "call\u{1f}Run\u{1f}5\u{1f}0",
    ]),
    ("PROGRAM Main\nVAR\na : ARRAY[0..4] OF POINTER TO Motor := 0;\nEND_VAR\nRun();\nEND_PROGRAM\n", &[
        "mask\u{1f}PROGRAM Main\nVAR\na : ARRAY[0..4] OF POINTER TO Motor := 0;\nEND_VAR\nRun();\nEND_PROGRAM\n",
        "strip\u{1f}PROGRAM Main\nVAR\na : ARRAY[0..4] OF POINTER TO Motor := 0;\nEND_VAR\nRun();\nEND_PROGRAM\n",
        "scope\u{1f}Main",
        "group\u{1f}VAR",
        "var\u{1f}a\u{1f}ARRAY[0..4] OF POINTER TO Motor\u{1f}3\u{1f}Motor",
        "end\u{1f}Main\u{1f}6",
        "call\u{1f}Run\u{1f}5\u{1f}0",
    ]),
    ("PROGRAM Main\nVAR\na AT %IX0.0: BOOL;\nEND_VAR\nRun();\nEND_PROGRAM\n", &[
        "mask\u{1f}PROGRAM Main\nVAR\na AT %IX0.0: BOOL;\nEND_VAR\nRun();\nEND_PROGRAM\n",
        "strip\u{1f}PROGRAM Main\nVAR\na AT %IX0.0: BOOL;\nEND_VAR\nRun();\nEND_PROGRAM\n",
        "scope\u{1f}Main",
        "group\u{1f}VAR",
        "var\u{1f}a\u{1f}BOOL\u{1f}3\u{1f}<none>",
        "end\u{1f}Main\u{1f}6",
        "call\u{1f}Run\u{1f}5\u{1f}0",
    ]),
    ("PROGRAM Main\nVAR\na AT %IX0.0 : BOOL;\nEND_VAR\nRun();\nEND_PROGRAM\n", &[
        "mask\u{1f}PROGRAM Main\nVAR\na AT %IX0.0 : BOOL;\nEND_VAR\nRun();\nEND_PROGRAM\n",
        "strip\u{1f}PROGRAM Main\nVAR\na AT %IX0.0 : BOOL;\nEND_VAR\nRun();\nEND_PROGRAM\n",
        "scope\u{1f}Main",
        "group\u{1f}VAR",
        "var\u{1f}a\u{1f}BOOL\u{1f}3\u{1f}<none>",
        "end\u{1f}Main\u{1f}6",
        "call\u{1f}Run\u{1f}5\u{1f}0",
    ]),
    ("PROGRAM Main\nVAR\na AT x:y : Foo;\nEND_VAR\nRun();\nEND_PROGRAM\n", &[
        "mask\u{1f}PROGRAM Main\nVAR\na AT x:y : Foo;\nEND_VAR\nRun();\nEND_PROGRAM\n",
        "strip\u{1f}PROGRAM Main\nVAR\na AT x:y : Foo;\nEND_VAR\nRun();\nEND_PROGRAM\n",
        "scope\u{1f}Main",
        "group\u{1f}VAR",
        "var\u{1f}a\u{1f}Foo\u{1f}3\u{1f}Foo",
        "end\u{1f}Main\u{1f}6",
        "call\u{1f}Run\u{1f}5\u{1f}0",
    ]),
    ("PROGRAM Main\nVAR\na AT : Foo;\nEND_VAR\nRun();\nEND_PROGRAM\n", &[
        "mask\u{1f}PROGRAM Main\nVAR\na AT : Foo;\nEND_VAR\nRun();\nEND_PROGRAM\n",
        "strip\u{1f}PROGRAM Main\nVAR\na AT : Foo;\nEND_VAR\nRun();\nEND_PROGRAM\n",
        "scope\u{1f}Main",
        "end\u{1f}Main\u{1f}6",
        "call\u{1f}Run\u{1f}5\u{1f}0",
    ]),
    ("PROGRAM Main\nVAR\na AT %IX0.0:BOOL : Bar;\nEND_VAR\nRun();\nEND_PROGRAM\n", &[
        "mask\u{1f}PROGRAM Main\nVAR\na AT %IX0.0:BOOL : Bar;\nEND_VAR\nRun();\nEND_PROGRAM\n",
        "strip\u{1f}PROGRAM Main\nVAR\na AT %IX0.0:BOOL : Bar;\nEND_VAR\nRun();\nEND_PROGRAM\n",
        "scope\u{1f}Main",
        "group\u{1f}VAR",
        "var\u{1f}a\u{1f}Bar\u{1f}3\u{1f}Bar",
        "end\u{1f}Main\u{1f}6",
        "call\u{1f}Run\u{1f}5\u{1f}0",
    ]),
    ("PROGRAM Main\nVAR\na at %IX0.0 : BOOL;\nEND_VAR\nRun();\nEND_PROGRAM\n", &[
        "mask\u{1f}PROGRAM Main\nVAR\na at %IX0.0 : BOOL;\nEND_VAR\nRun();\nEND_PROGRAM\n",
        "strip\u{1f}PROGRAM Main\nVAR\na at %IX0.0 : BOOL;\nEND_VAR\nRun();\nEND_PROGRAM\n",
        "scope\u{1f}Main",
        "end\u{1f}Main\u{1f}6",
        "call\u{1f}Run\u{1f}5\u{1f}0",
    ]),
    ("PROGRAM Main\nVAR\na : Foo;;\nEND_VAR\nRun();\nEND_PROGRAM\n", &[
        "mask\u{1f}PROGRAM Main\nVAR\na : Foo;;\nEND_VAR\nRun();\nEND_PROGRAM\n",
        "strip\u{1f}PROGRAM Main\nVAR\na : Foo;;\nEND_VAR\nRun();\nEND_PROGRAM\n",
        "scope\u{1f}Main",
        "group\u{1f}VAR",
        "var\u{1f}a\u{1f}Foo\u{1f}3\u{1f}Foo",
        "end\u{1f}Main\u{1f}6",
        "call\u{1f}Run\u{1f}5\u{1f}0",
    ]),
    ("PROGRAM Main\nVAR\na:;\nEND_VAR\nRun();\nEND_PROGRAM\n", &[
        "mask\u{1f}PROGRAM Main\nVAR\na:;\nEND_VAR\nRun();\nEND_PROGRAM\n",
        "strip\u{1f}PROGRAM Main\nVAR\na:;\nEND_VAR\nRun();\nEND_PROGRAM\n",
        "scope\u{1f}Main",
        "group\u{1f}VAR",
        "var\u{1f}a\u{1f}\u{1f}3\u{1f}<none>",
        "end\u{1f}Main\u{1f}6",
        "call\u{1f}Run\u{1f}5\u{1f}0",
    ]),
    ("PROGRAM Main\nVAR\na : Foo ;\nEND_VAR\nRun();\nEND_PROGRAM\n", &[
        "mask\u{1f}PROGRAM Main\nVAR\na : Foo ;\nEND_VAR\nRun();\nEND_PROGRAM\n",
        "strip\u{1f}PROGRAM Main\nVAR\na : Foo ;\nEND_VAR\nRun();\nEND_PROGRAM\n",
        "scope\u{1f}Main",
        "group\u{1f}VAR",
        "var\u{1f}a\u{1f}Foo\u{1f}3\u{1f}Foo",
        "end\u{1f}Main\u{1f}6",
        "call\u{1f}Run\u{1f}5\u{1f}0",
    ]),
    ("PROGRAM Main\nVAR\na : STRING := 'Fake()';\nEND_VAR\nRun();\nEND_PROGRAM\n", &[
        "mask\u{1f}PROGRAM Main\nVAR\na : STRING :=         ;\nEND_VAR\nRun();\nEND_PROGRAM\n",
        "strip\u{1f}PROGRAM Main\nVAR\na : STRING := 'Fake()';\nEND_VAR\nRun();\nEND_PROGRAM\n",
        "scope\u{1f}Main",
        "group\u{1f}VAR",
        "var\u{1f}a\u{1f}STRING\u{1f}3\u{1f}<none>",
        "end\u{1f}Main\u{1f}6",
        "call\u{1f}Run\u{1f}5\u{1f}0",
    ]),
    ("PROGRAM Main\nVAR\na : ARRAY[0..4] OF\n  Motor;\nEND_VAR\nRun();\nEND_PROGRAM\n", &[
        "mask\u{1f}PROGRAM Main\nVAR\na : ARRAY[0..4] OF\n  Motor;\nEND_VAR\nRun();\nEND_PROGRAM\n",
        "strip\u{1f}PROGRAM Main\nVAR\na : ARRAY[0..4] OF\n  Motor;\nEND_VAR\nRun();\nEND_PROGRAM\n",
        "scope\u{1f}Main",
        "group\u{1f}VAR",
        "var\u{1f}a\u{1f}ARRAY[0..4] OF\u{1f}3\u{1f}<none>",
        "end\u{1f}Main\u{1f}7",
        "call\u{1f}Run\u{1f}6\u{1f}0",
    ]),
    ("PROGRAM Main\nVAR\na, b AT %IX0.0 : Type;\nEND_VAR\nRun();\nEND_PROGRAM\n", &[
        "mask\u{1f}PROGRAM Main\nVAR\na, b AT %IX0.0 : Type;\nEND_VAR\nRun();\nEND_PROGRAM\n",
        "strip\u{1f}PROGRAM Main\nVAR\na, b AT %IX0.0 : Type;\nEND_VAR\nRun();\nEND_PROGRAM\n",
        "scope\u{1f}Main",
        "group\u{1f}VAR",
        "var\u{1f}a\u{1f}Type\u{1f}3\u{1f}Type",
        "var\u{1f}b\u{1f}Type\u{1f}3\u{1f}Type",
        "end\u{1f}Main\u{1f}6",
        "call\u{1f}Run\u{1f}5\u{1f}0",
    ]),
    ("PROGRAM Main\nVAR\na :\tMotor;\nEND_VAR\nRun();\nEND_PROGRAM\n", &[
        "mask\u{1f}PROGRAM Main\nVAR\na :\tMotor;\nEND_VAR\nRun();\nEND_PROGRAM\n",
        "strip\u{1f}PROGRAM Main\nVAR\na :\tMotor;\nEND_VAR\nRun();\nEND_PROGRAM\n",
        "scope\u{1f}Main",
        "group\u{1f}VAR",
        "var\u{1f}a\u{1f}Motor\u{1f}3\u{1f}Motor",
        "end\u{1f}Main\u{1f}6",
        "call\u{1f}Run\u{1f}5\u{1f}0",
    ]),
    ("PROGRAM Main\nVAR\na : Motor; // Fake: Wrong;\nEND_VAR\nRun();\nEND_PROGRAM\n", &[
        "mask\u{1f}PROGRAM Main\nVAR\na : Motor;                \nEND_VAR\nRun();\nEND_PROGRAM\n",
        "strip\u{1f}PROGRAM Main\nVAR\na : Motor;                \nEND_VAR\nRun();\nEND_PROGRAM\n",
        "comment\u{1f}Fake: Wrong;",
        "scope\u{1f}Main",
        "group\u{1f}VAR",
        "var\u{1f}a\u{1f}Motor\u{1f}3\u{1f}Motor",
        "end\u{1f}Main\u{1f}6",
        "call\u{1f}Run\u{1f}5\u{1f}0",
    ]),
    ("PROGRAM Main\nVAR\na: Foo := 0; b: Bar;\nEND_VAR\nRun();\nEND_PROGRAM\n", &[
        "mask\u{1f}PROGRAM Main\nVAR\na: Foo := 0; b: Bar;\nEND_VAR\nRun();\nEND_PROGRAM\n",
        "strip\u{1f}PROGRAM Main\nVAR\na: Foo := 0; b: Bar;\nEND_VAR\nRun();\nEND_PROGRAM\n",
        "scope\u{1f}Main",
        "group\u{1f}VAR",
        "var\u{1f}a\u{1f}Foo\u{1f}3\u{1f}Foo",
        "end\u{1f}Main\u{1f}6",
        "call\u{1f}Run\u{1f}5\u{1f}0",
    ]),
    ("PROGRAM Main\nVAR\na : Motor\rOther;\nEND_VAR\nRun();\nEND_PROGRAM\n", &[
        "mask\u{1f}PROGRAM Main\nVAR\na : Motor\rOther;\nEND_VAR\nRun();\nEND_PROGRAM\n",
        "strip\u{1f}PROGRAM Main\nVAR\na : Motor\rOther;\nEND_VAR\nRun();\nEND_PROGRAM\n",
        "scope\u{1f}Main",
        "end\u{1f}Main\u{1f}6",
        "call\u{1f}Run\u{1f}5\u{1f}0",
    ]),
    ("PROGRAM Main\nVAR\na : Motor Other;\nEND_VAR\nRun();\nEND_PROGRAM\n", &[
        "mask\u{1f}PROGRAM Main\nVAR\na : Motor Other;\nEND_VAR\nRun();\nEND_PROGRAM\n",
        "strip\u{1f}PROGRAM Main\nVAR\na : Motor Other;\nEND_VAR\nRun();\nEND_PROGRAM\n",
        "scope\u{1f}Main",
        "end\u{1f}Main\u{1f}6",
        "call\u{1f}Run\u{1f}5\u{1f}0",
    ]),
    ("PROGRAM Main\nVAR\na : Motor Other;\nEND_VAR\nRun();\nEND_PROGRAM\n", &[
        "mask\u{1f}PROGRAM Main\nVAR\na : Motor Other;\nEND_VAR\nRun();\nEND_PROGRAM\n",
        "strip\u{1f}PROGRAM Main\nVAR\na : Motor Other;\nEND_VAR\nRun();\nEND_PROGRAM\n",
        "scope\u{1f}Main",
        "end\u{1f}Main\u{1f}6",
        "call\u{1f}Run\u{1f}5\u{1f}0",
    ]),
    ("PROGRAM Main\nVAR\na : MotorOther;\nEND_VAR\nRun();\nEND_PROGRAM\n", &[
        "mask\u{1f}PROGRAM Main\nVAR\na : MotorOther;\nEND_VAR\nRun();\nEND_PROGRAM\n",
        "strip\u{1f}PROGRAM Main\nVAR\na : MotorOther;\nEND_VAR\nRun();\nEND_PROGRAM\n",
        "scope\u{1f}Main",
        "group\u{1f}VAR",
        "var\u{1f}a\u{1f}MotorOther\u{1f}3\u{1f}<none>",
        "end\u{1f}Main\u{1f}6",
        "call\u{1f}Run\u{1f}5\u{1f}0",
    ]),
    ("PROGRAM Main\nVAR\na : Foo;\nb : Bar;\nEND_VAR\nRun();\nEND_PROGRAM\n", &[
        "mask\u{1f}PROGRAM Main\nVAR\na : Foo;\nb : Bar;\nEND_VAR\nRun();\nEND_PROGRAM\n",
        "strip\u{1f}PROGRAM Main\nVAR\na : Foo;\nb : Bar;\nEND_VAR\nRun();\nEND_PROGRAM\n",
        "scope\u{1f}Main",
        "group\u{1f}VAR",
        "var\u{1f}a\u{1f}Foo\u{1f}3\u{1f}Foo",
        "var\u{1f}b\u{1f}Bar\u{1f}4\u{1f}Bar",
        "end\u{1f}Main\u{1f}7",
        "call\u{1f}Run\u{1f}6\u{1f}0",
    ]),
    ("PROGRAM Main\nVAR\na : REFERENCE TO POINTER TO Namespace.Type;\nEND_VAR\nRun();\nEND_PROGRAM\n", &[
        "mask\u{1f}PROGRAM Main\nVAR\na : REFERENCE TO POINTER TO Namespace.Type;\nEND_VAR\nRun();\nEND_PROGRAM\n",
        "strip\u{1f}PROGRAM Main\nVAR\na : REFERENCE TO POINTER TO Namespace.Type;\nEND_VAR\nRun();\nEND_PROGRAM\n",
        "scope\u{1f}Main",
        "group\u{1f}VAR",
        "var\u{1f}a\u{1f}REFERENCE TO POINTER TO Namespace.Type\u{1f}3\u{1f}Namespace.Type",
        "end\u{1f}Main\u{1f}6",
        "call\u{1f}Run\u{1f}5\u{1f}0",
    ]),
    ("PROGRAM Main\nVAR\na : ARRAY[0..4]OFMotor;\nEND_VAR\nRun();\nEND_PROGRAM\n", &[
        "mask\u{1f}PROGRAM Main\nVAR\na : ARRAY[0..4]OFMotor;\nEND_VAR\nRun();\nEND_PROGRAM\n",
        "strip\u{1f}PROGRAM Main\nVAR\na : ARRAY[0..4]OFMotor;\nEND_VAR\nRun();\nEND_PROGRAM\n",
        "scope\u{1f}Main",
        "group\u{1f}VAR",
        "var\u{1f}a\u{1f}ARRAY[0..4]OFMotor\u{1f}3\u{1f}Motor",
        "end\u{1f}Main\u{1f}6",
        "call\u{1f}Run\u{1f}5\u{1f}0",
    ]),
    ("PROGRAM Main\nVAR\na : POINTER TOMotor;\nEND_VAR\nRun();\nEND_PROGRAM\n", &[
        "mask\u{1f}PROGRAM Main\nVAR\na : POINTER TOMotor;\nEND_VAR\nRun();\nEND_PROGRAM\n",
        "strip\u{1f}PROGRAM Main\nVAR\na : POINTER TOMotor;\nEND_VAR\nRun();\nEND_PROGRAM\n",
        "scope\u{1f}Main",
        "group\u{1f}VAR",
        "var\u{1f}a\u{1f}POINTER TOMotor\u{1f}3\u{1f}Motor",
        "end\u{1f}Main\u{1f}6",
        "call\u{1f}Run\u{1f}5\u{1f}0",
    ]),
    ("PROGRAM Main\nVAR\na : ARRAY[*] OF ARRAY[-5..-1] OF Namespace.Type;\nEND_VAR\nRun();\nEND_PROGRAM\n", &[
        "mask\u{1f}PROGRAM Main\nVAR\na : ARRAY[*] OF ARRAY[-5..-1] OF Namespace.Type;\nEND_VAR\nRun();\nEND_PROGRAM\n",
        "strip\u{1f}PROGRAM Main\nVAR\na : ARRAY[*] OF ARRAY[-5..-1] OF Namespace.Type;\nEND_VAR\nRun();\nEND_PROGRAM\n",
        "scope\u{1f}Main",
        "group\u{1f}VAR",
        "var\u{1f}a\u{1f}ARRAY[*] OF ARRAY[-5..-1] OF Namespace.Type\u{1f}3\u{1f}Namespace.Type",
        "end\u{1f}Main\u{1f}6",
        "call\u{1f}Run\u{1f}5\u{1f}0",
    ]),
    ("FUNCTION_BLOCK Motor EXTENDS N.Base IMPLEMENTS A, B\nEND_FUNCTION_BLOCK", &[
        "mask\u{1f}FUNCTION_BLOCK Motor EXTENDS N.Base IMPLEMENTS A, B\nEND_FUNCTION_BLOCK",
        "strip\u{1f}FUNCTION_BLOCK Motor EXTENDS N.Base IMPLEMENTS A, B\nEND_FUNCTION_BLOCK",
        "scope\u{1f}Motor",
        "inherit\u{1f}Motor\u{1f}N.Base\u{1f}A\u{1f}B",
        "end\u{1f}Motor\u{1f}2",
    ]),
    ("PROGRAM Main\nVAR\na : Motor;\nEND_VAR\nA (); B.Run ();\nEND_PROGRAM\n", &[
        "mask\u{1f}PROGRAM Main\nVAR\na : Motor;\nEND_VAR\nA (); B.Run ();\nEND_PROGRAM\n",
        "strip\u{1f}PROGRAM Main\nVAR\na : Motor;\nEND_VAR\nA (); B.Run ();\nEND_PROGRAM\n",
        "scope\u{1f}Main",
        "group\u{1f}VAR",
        "var\u{1f}a\u{1f}Motor\u{1f}3\u{1f}Motor",
        "end\u{1f}Main\u{1f}6",
        "call\u{1f}A\u{1f}5\u{1f}0",
        "call\u{1f}B.Run\u{1f}5\u{1f}6",
    ]),
    ("FUNCTION_BLOCK\tMotor\tEXTENDS\tN.Base\tIMPLEMENTS\tA,\tB\nEND_FUNCTION_BLOCK", &[
        "mask\u{1f}FUNCTION_BLOCK\tMotor\tEXTENDS\tN.Base\tIMPLEMENTS\tA,\tB\nEND_FUNCTION_BLOCK",
        "strip\u{1f}FUNCTION_BLOCK\tMotor\tEXTENDS\tN.Base\tIMPLEMENTS\tA,\tB\nEND_FUNCTION_BLOCK",
        "scope\u{1f}Motor",
        "inherit\u{1f}Motor\u{1f}N.Base\u{1f}A\u{1f}B",
        "end\u{1f}Motor\u{1f}2",
    ]),
    ("PROGRAM Main\nVAR\na\t:\tMotor;\nEND_VAR\nA\t(); B.Run\t();\nEND_PROGRAM\n", &[
        "mask\u{1f}PROGRAM Main\nVAR\na\t:\tMotor;\nEND_VAR\nA\t(); B.Run\t();\nEND_PROGRAM\n",
        "strip\u{1f}PROGRAM Main\nVAR\na\t:\tMotor;\nEND_VAR\nA\t(); B.Run\t();\nEND_PROGRAM\n",
        "scope\u{1f}Main",
        "group\u{1f}VAR",
        "var\u{1f}a\u{1f}Motor\u{1f}3\u{1f}Motor",
        "end\u{1f}Main\u{1f}6",
        "call\u{1f}A\u{1f}5\u{1f}0",
        "call\u{1f}B.Run\u{1f}5\u{1f}6",
    ]),
    ("FUNCTION_BLOCK\rMotor\rEXTENDS\rN.Base\rIMPLEMENTS\rA,\rB\nEND_FUNCTION_BLOCK", &[
        "mask\u{1f}FUNCTION_BLOCK\rMotor\rEXTENDS\rN.Base\rIMPLEMENTS\rA,\rB\nEND_FUNCTION_BLOCK",
        "strip\u{1f}FUNCTION_BLOCK\rMotor\rEXTENDS\rN.Base\rIMPLEMENTS\rA,\rB\nEND_FUNCTION_BLOCK",
        "scope\u{1f}Motor",
        "inherit\u{1f}Motor\u{1f}N.Base\u{1f}A\u{1f}B",
        "end\u{1f}Motor\u{1f}2",
    ]),
    ("PROGRAM Main\nVAR\na\r:\rMotor;\nEND_VAR\nA\r(); B.Run\r();\nEND_PROGRAM\n", &[
        "mask\u{1f}PROGRAM Main\nVAR\na\r:\rMotor;\nEND_VAR\nA\r(); B.Run\r();\nEND_PROGRAM\n",
        "strip\u{1f}PROGRAM Main\nVAR\na\r:\rMotor;\nEND_VAR\nA\r(); B.Run\r();\nEND_PROGRAM\n",
        "scope\u{1f}Main",
        "group\u{1f}VAR",
        "var\u{1f}a\u{1f}Motor\u{1f}3\u{1f}Motor",
        "end\u{1f}Main\u{1f}6",
        "call\u{1f}A\u{1f}5\u{1f}0",
        "call\u{1f}B.Run\u{1f}5\u{1f}6",
    ]),
    ("FUNCTION_BLOCK\r\nMotor\r\nEXTENDS\r\nN.Base\r\nIMPLEMENTS\r\nA,\r\nB\nEND_FUNCTION_BLOCK", &[
        "mask\u{1f}FUNCTION_BLOCK\r\nMotor\r\nEXTENDS\r\nN.Base\r\nIMPLEMENTS\r\nA,\r\nB\nEND_FUNCTION_BLOCK",
        "strip\u{1f}FUNCTION_BLOCK\r\nMotor\r\nEXTENDS\r\nN.Base\r\nIMPLEMENTS\r\nA,\r\nB\nEND_FUNCTION_BLOCK",
        "inherit\u{1f}Motor\u{1f}N.Base\u{1f}A\u{1f}B",
    ]),
    ("PROGRAM Main\nVAR\na\r\n:\r\nMotor;\nEND_VAR\nA\r\n(); B.Run\r\n();\nEND_PROGRAM\n", &[
        "mask\u{1f}PROGRAM Main\nVAR\na\r\n:\r\nMotor;\nEND_VAR\nA\r\n(); B.Run\r\n();\nEND_PROGRAM\n",
        "strip\u{1f}PROGRAM Main\nVAR\na\r\n:\r\nMotor;\nEND_VAR\nA\r\n(); B.Run\r\n();\nEND_PROGRAM\n",
        "scope\u{1f}Main",
        "end\u{1f}Main\u{1f}10",
    ]),
    ("FUNCTION_BLOCK\nMotor\nEXTENDS\nN.Base\nIMPLEMENTS\nA,\nB\nEND_FUNCTION_BLOCK", &[
        "mask\u{1f}FUNCTION_BLOCK\nMotor\nEXTENDS\nN.Base\nIMPLEMENTS\nA,\nB\nEND_FUNCTION_BLOCK",
        "strip\u{1f}FUNCTION_BLOCK\nMotor\nEXTENDS\nN.Base\nIMPLEMENTS\nA,\nB\nEND_FUNCTION_BLOCK",
        "inherit\u{1f}Motor\u{1f}N.Base\u{1f}A\u{1f}B",
    ]),
    ("PROGRAM Main\nVAR\na\n:\nMotor;\nEND_VAR\nA\n(); B.Run\n();\nEND_PROGRAM\n", &[
        "mask\u{1f}PROGRAM Main\nVAR\na\n:\nMotor;\nEND_VAR\nA\n(); B.Run\n();\nEND_PROGRAM\n",
        "strip\u{1f}PROGRAM Main\nVAR\na\n:\nMotor;\nEND_VAR\nA\n(); B.Run\n();\nEND_PROGRAM\n",
        "scope\u{1f}Main",
        "end\u{1f}Main\u{1f}10",
    ]),
    ("FUNCTION_BLOCK﻿Motor﻿EXTENDS﻿N.Base﻿IMPLEMENTS﻿A,﻿B\nEND_FUNCTION_BLOCK", &[
        "mask\u{1f}FUNCTION_BLOCK﻿Motor﻿EXTENDS﻿N.Base﻿IMPLEMENTS﻿A,﻿B\nEND_FUNCTION_BLOCK",
        "strip\u{1f}FUNCTION_BLOCK﻿Motor﻿EXTENDS﻿N.Base﻿IMPLEMENTS﻿A,﻿B\nEND_FUNCTION_BLOCK",
        "scope\u{1f}Motor",
        "inherit\u{1f}Motor\u{1f}N.Base\u{1f}A\u{1f}B",
        "end\u{1f}Motor\u{1f}2",
    ]),
    ("PROGRAM Main\nVAR\na﻿:﻿Motor;\nEND_VAR\nA﻿(); B.Run﻿();\nEND_PROGRAM\n", &[
        "mask\u{1f}PROGRAM Main\nVAR\na﻿:﻿Motor;\nEND_VAR\nA﻿(); B.Run﻿();\nEND_PROGRAM\n",
        "strip\u{1f}PROGRAM Main\nVAR\na﻿:﻿Motor;\nEND_VAR\nA﻿(); B.Run﻿();\nEND_PROGRAM\n",
        "scope\u{1f}Main",
        "group\u{1f}VAR",
        "var\u{1f}a\u{1f}Motor\u{1f}3\u{1f}Motor",
        "end\u{1f}Main\u{1f}6",
        "call\u{1f}A\u{1f}5\u{1f}0",
        "call\u{1f}B.Run\u{1f}5\u{1f}6",
    ]),
    ("FUNCTION_BLOCK Motor EXTENDS N.Base IMPLEMENTS A, B\nEND_FUNCTION_BLOCK", &[
        "mask\u{1f}FUNCTION_BLOCK Motor EXTENDS N.Base IMPLEMENTS A, B\nEND_FUNCTION_BLOCK",
        "strip\u{1f}FUNCTION_BLOCK Motor EXTENDS N.Base IMPLEMENTS A, B\nEND_FUNCTION_BLOCK",
        "scope\u{1f}Motor",
        "inherit\u{1f}Motor\u{1f}N.Base\u{1f}A\u{1f}B",
        "end\u{1f}Motor\u{1f}2",
    ]),
    ("PROGRAM Main\nVAR\na : Motor;\nEND_VAR\nA (); B.Run ();\nEND_PROGRAM\n", &[
        "mask\u{1f}PROGRAM Main\nVAR\na : Motor;\nEND_VAR\nA (); B.Run ();\nEND_PROGRAM\n",
        "strip\u{1f}PROGRAM Main\nVAR\na : Motor;\nEND_VAR\nA (); B.Run ();\nEND_PROGRAM\n",
        "scope\u{1f}Main",
        "group\u{1f}VAR",
        "var\u{1f}a\u{1f}Motor\u{1f}3\u{1f}Motor",
        "end\u{1f}Main\u{1f}6",
        "call\u{1f}A\u{1f}5\u{1f}0",
        "call\u{1f}B.Run\u{1f}5\u{1f}6",
    ]),
    ("FUNCTION_BLOCKMotorEXTENDSN.BaseIMPLEMENTSA,B\nEND_FUNCTION_BLOCK", &[
        "mask\u{1f}FUNCTION_BLOCKMotorEXTENDSN.BaseIMPLEMENTSA,B\nEND_FUNCTION_BLOCK",
        "strip\u{1f}FUNCTION_BLOCKMotorEXTENDSN.BaseIMPLEMENTSA,B\nEND_FUNCTION_BLOCK",
    ]),
    ("PROGRAM Main\nVAR\na:Motor;\nEND_VAR\nA(); B.Run();\nEND_PROGRAM\n", &[
        "mask\u{1f}PROGRAM Main\nVAR\na:Motor;\nEND_VAR\nA(); B.Run();\nEND_PROGRAM\n",
        "strip\u{1f}PROGRAM Main\nVAR\na:Motor;\nEND_VAR\nA(); B.Run();\nEND_PROGRAM\n",
        "scope\u{1f}Main",
        "end\u{1f}Main\u{1f}6",
    ]),
    ("FUNCTION_BLOCK Motor EXTENDS N.Base IMPLEMENTS A, B\nEND_FUNCTION_BLOCK", &[
        "mask\u{1f}FUNCTION_BLOCK Motor EXTENDS N.Base IMPLEMENTS A, B\nEND_FUNCTION_BLOCK",
        "strip\u{1f}FUNCTION_BLOCK Motor EXTENDS N.Base IMPLEMENTS A, B\nEND_FUNCTION_BLOCK",
        "scope\u{1f}Motor",
        "inherit\u{1f}Motor\u{1f}N.Base\u{1f}A\u{1f}B",
        "end\u{1f}Motor\u{1f}2",
    ]),
    ("PROGRAM Main\nVAR\na : Motor;\nEND_VAR\nA (); B.Run ();\nEND_PROGRAM\n", &[
        "mask\u{1f}PROGRAM Main\nVAR\na : Motor;\nEND_VAR\nA (); B.Run ();\nEND_PROGRAM\n",
        "strip\u{1f}PROGRAM Main\nVAR\na : Motor;\nEND_VAR\nA (); B.Run ();\nEND_PROGRAM\n",
        "scope\u{1f}Main",
        "group\u{1f}VAR",
        "var\u{1f}a\u{1f}Motor\u{1f}3\u{1f}Motor",
        "end\u{1f}Main\u{1f}6",
        "call\u{1f}A\u{1f}5\u{1f}0",
        "call\u{1f}B.Run\u{1f}5\u{1f}6",
    ]),
    ("FUNCTION_BLOCK Motor EXTENDS N.Base IMPLEMENTS A, B\nEND_FUNCTION_BLOCK", &[
        "mask\u{1f}FUNCTION_BLOCK Motor EXTENDS N.Base IMPLEMENTS A, B\nEND_FUNCTION_BLOCK",
        "strip\u{1f}FUNCTION_BLOCK Motor EXTENDS N.Base IMPLEMENTS A, B\nEND_FUNCTION_BLOCK",
        "scope\u{1f}Motor",
        "inherit\u{1f}Motor\u{1f}N.Base\u{1f}A\u{1f}B",
        "end\u{1f}Motor\u{1f}2",
    ]),
    ("PROGRAM Main\nVAR\na : Motor;\nEND_VAR\nA (); B.Run ();\nEND_PROGRAM\n", &[
        "mask\u{1f}PROGRAM Main\nVAR\na : Motor;\nEND_VAR\nA (); B.Run ();\nEND_PROGRAM\n",
        "strip\u{1f}PROGRAM Main\nVAR\na : Motor;\nEND_VAR\nA (); B.Run ();\nEND_PROGRAM\n",
        "scope\u{1f}Main",
        "group\u{1f}VAR",
        "var\u{1f}a\u{1f}Motor\u{1f}3\u{1f}Motor",
        "end\u{1f}Main\u{1f}6",
        "call\u{1f}A\u{1f}5\u{1f}0",
        "call\u{1f}B.Run\u{1f}5\u{1f}6",
    ]),
    ("FUNCTION_BLOCK Motor EXTENDS N.Base IMPLEMENTS A, B\nEND_FUNCTION_BLOCK", &[
        "mask\u{1f}FUNCTION_BLOCK Motor EXTENDS N.Base IMPLEMENTS A, B\nEND_FUNCTION_BLOCK",
        "strip\u{1f}FUNCTION_BLOCK Motor EXTENDS N.Base IMPLEMENTS A, B\nEND_FUNCTION_BLOCK",
        "scope\u{1f}Motor",
        "inherit\u{1f}Motor\u{1f}N.Base\u{1f}A\u{1f}B",
        "end\u{1f}Motor\u{1f}2",
    ]),
    ("PROGRAM Main\nVAR\na : Motor;\nEND_VAR\nA (); B.Run ();\nEND_PROGRAM\n", &[
        "mask\u{1f}PROGRAM Main\nVAR\na : Motor;\nEND_VAR\nA (); B.Run ();\nEND_PROGRAM\n",
        "strip\u{1f}PROGRAM Main\nVAR\na : Motor;\nEND_VAR\nA (); B.Run ();\nEND_PROGRAM\n",
        "scope\u{1f}Main",
        "group\u{1f}VAR",
        "var\u{1f}a\u{1f}Motor\u{1f}3\u{1f}Motor",
        "end\u{1f}Main\u{1f}6",
        "call\u{1f}A\u{1f}5\u{1f}0",
        "call\u{1f}B.Run\u{1f}5\u{1f}6",
    ]),
    ("FUNCTION_BLOCK A EXTENDS Base IMPLEMENTS I.First, ISecond\nEND_FUNCTION_BLOCK\nPROGRAM B IMPLEMENTS K, L\nEND_PROGRAM", &[
        "mask\u{1f}FUNCTION_BLOCK A EXTENDS Base IMPLEMENTS I.First, ISecond\nEND_FUNCTION_BLOCK\nPROGRAM B IMPLEMENTS K, L\nEND_PROGRAM",
        "strip\u{1f}FUNCTION_BLOCK A EXTENDS Base IMPLEMENTS I.First, ISecond\nEND_FUNCTION_BLOCK\nPROGRAM B IMPLEMENTS K, L\nEND_PROGRAM",
        "scope\u{1f}A",
        "scope\u{1f}B",
        "inherit\u{1f}A\u{1f}Base\u{1f}I",
        "inherit\u{1f}B\u{1f}<none>\u{1f}K\u{1f}L",
        "end\u{1f}A\u{1f}2",
        "end\u{1f}B\u{1f}4",
    ]),
    (" FUNCTION_BLOCK A EXTENDS Base IMPLEMENTS I.First, ISecond\nEND_FUNCTION_BLOCK\nPROGRAM B IMPLEMENTS K, L\nEND_PROGRAM", &[
        "mask\u{1f} FUNCTION_BLOCK A EXTENDS Base IMPLEMENTS I.First, ISecond\nEND_FUNCTION_BLOCK\nPROGRAM B IMPLEMENTS K, L\nEND_PROGRAM",
        "strip\u{1f} FUNCTION_BLOCK A EXTENDS Base IMPLEMENTS I.First, ISecond\nEND_FUNCTION_BLOCK\nPROGRAM B IMPLEMENTS K, L\nEND_PROGRAM",
        "scope\u{1f}A",
        "scope\u{1f}B",
        "inherit\u{1f}A\u{1f}Base\u{1f}I",
        "inherit\u{1f}B\u{1f}<none>\u{1f}K\u{1f}L",
        "end\u{1f}A\u{1f}2",
        "end\u{1f}B\u{1f}4",
    ]),
    ("\tFUNCTION_BLOCK A EXTENDS Base IMPLEMENTS I.First, ISecond\nEND_FUNCTION_BLOCK\nPROGRAM B IMPLEMENTS K, L\nEND_PROGRAM", &[
        "mask\u{1f}\tFUNCTION_BLOCK A EXTENDS Base IMPLEMENTS I.First, ISecond\nEND_FUNCTION_BLOCK\nPROGRAM B IMPLEMENTS K, L\nEND_PROGRAM",
        "strip\u{1f}\tFUNCTION_BLOCK A EXTENDS Base IMPLEMENTS I.First, ISecond\nEND_FUNCTION_BLOCK\nPROGRAM B IMPLEMENTS K, L\nEND_PROGRAM",
        "scope\u{1f}A",
        "scope\u{1f}B",
        "inherit\u{1f}A\u{1f}Base\u{1f}I",
        "inherit\u{1f}B\u{1f}<none>\u{1f}K\u{1f}L",
        "end\u{1f}A\u{1f}2",
        "end\u{1f}B\u{1f}4",
    ]),
    ("﻿FUNCTION_BLOCK A EXTENDS Base IMPLEMENTS I.First, ISecond\nEND_FUNCTION_BLOCK\nPROGRAM B IMPLEMENTS K, L\nEND_PROGRAM", &[
        "mask\u{1f}﻿FUNCTION_BLOCK A EXTENDS Base IMPLEMENTS I.First, ISecond\nEND_FUNCTION_BLOCK\nPROGRAM B IMPLEMENTS K, L\nEND_PROGRAM",
        "strip\u{1f}﻿FUNCTION_BLOCK A EXTENDS Base IMPLEMENTS I.First, ISecond\nEND_FUNCTION_BLOCK\nPROGRAM B IMPLEMENTS K, L\nEND_PROGRAM",
        "scope\u{1f}A",
        "scope\u{1f}B",
        "inherit\u{1f}A\u{1f}Base\u{1f}I",
        "inherit\u{1f}B\u{1f}<none>\u{1f}K\u{1f}L",
        "end\u{1f}A\u{1f}2",
        "end\u{1f}B\u{1f}4",
    ]),
    ("FUNCTION_BLOCK A EXTENDS Base IMPLEMENTS I.First, ISecond\nEND_FUNCTION_BLOCK\nPROGRAM B IMPLEMENTS K, L\nEND_PROGRAM", &[
        "mask\u{1f}FUNCTION_BLOCK A EXTENDS Base IMPLEMENTS I.First, ISecond\nEND_FUNCTION_BLOCK\nPROGRAM B IMPLEMENTS K, L\nEND_PROGRAM",
        "strip\u{1f}FUNCTION_BLOCK A EXTENDS Base IMPLEMENTS I.First, ISecond\nEND_FUNCTION_BLOCK\nPROGRAM B IMPLEMENTS K, L\nEND_PROGRAM",
        "scope\u{1f}B",
        "inherit\u{1f}B\u{1f}<none>\u{1f}K\u{1f}L",
        "end\u{1f}B\u{1f}4",
    ]),
    ("\rFUNCTION_BLOCK A EXTENDS Base IMPLEMENTS I.First, ISecond\nEND_FUNCTION_BLOCK\nPROGRAM B IMPLEMENTS K, L\nEND_PROGRAM", &[
        "mask\u{1f}\rFUNCTION_BLOCK A EXTENDS Base IMPLEMENTS I.First, ISecond\nEND_FUNCTION_BLOCK\nPROGRAM B IMPLEMENTS K, L\nEND_PROGRAM",
        "strip\u{1f}\rFUNCTION_BLOCK A EXTENDS Base IMPLEMENTS I.First, ISecond\nEND_FUNCTION_BLOCK\nPROGRAM B IMPLEMENTS K, L\nEND_PROGRAM",
        "scope\u{1f}A",
        "scope\u{1f}B",
        "inherit\u{1f}A\u{1f}Base\u{1f}I",
        "inherit\u{1f}B\u{1f}<none>\u{1f}K\u{1f}L",
        "end\u{1f}A\u{1f}2",
        "end\u{1f}B\u{1f}4",
    ]),
    (" FUNCTION_BLOCK A EXTENDS Base IMPLEMENTS I.First, ISecond\nEND_FUNCTION_BLOCK\nPROGRAM B IMPLEMENTS K, L\nEND_PROGRAM", &[
        "mask\u{1f} FUNCTION_BLOCK A EXTENDS Base IMPLEMENTS I.First, ISecond\nEND_FUNCTION_BLOCK\nPROGRAM B IMPLEMENTS K, L\nEND_PROGRAM",
        "strip\u{1f} FUNCTION_BLOCK A EXTENDS Base IMPLEMENTS I.First, ISecond\nEND_FUNCTION_BLOCK\nPROGRAM B IMPLEMENTS K, L\nEND_PROGRAM",
        "scope\u{1f}A",
        "scope\u{1f}B",
        "inherit\u{1f}A\u{1f}Base\u{1f}I",
        "inherit\u{1f}B\u{1f}<none>\u{1f}K\u{1f}L",
        "end\u{1f}A\u{1f}2",
        "end\u{1f}B\u{1f}4",
    ]),
    ("PROGRAM Main\nVAR\nworker : FB_Worker;\nEND_VAR\n'😀'; Call();\nEND_PROGRAM\n", &[
        "mask\u{1f}PROGRAM Main\nVAR\nworker : FB_Worker;\nEND_VAR\n    ; Call();\nEND_PROGRAM\n",
        "strip\u{1f}PROGRAM Main\nVAR\nworker : FB_Worker;\nEND_VAR\n'😀'; Call();\nEND_PROGRAM\n",
        "scope\u{1f}Main",
        "group\u{1f}VAR",
        "var\u{1f}worker\u{1f}FB_Worker\u{1f}3\u{1f}FB_Worker",
        "end\u{1f}Main\u{1f}6",
        "call\u{1f}Call\u{1f}5\u{1f}6",
    ]),
    ("PROGRAM Main\nVAR\nworker : FB_Worker;\nEND_VAR\n\"a\"\"b\"; Call();\nEND_PROGRAM\n", &[
        "mask\u{1f}PROGRAM Main\nVAR\nworker : FB_Worker;\nEND_VAR\n      ; Call();\nEND_PROGRAM\n",
        "strip\u{1f}PROGRAM Main\nVAR\nworker : FB_Worker;\nEND_VAR\n\"a\"\"b\"; Call();\nEND_PROGRAM\n",
        "scope\u{1f}Main",
        "group\u{1f}VAR",
        "var\u{1f}worker\u{1f}FB_Worker\u{1f}3\u{1f}FB_Worker",
        "end\u{1f}Main\u{1f}6",
        "call\u{1f}Call\u{1f}5\u{1f}8",
    ]),
    ("PROGRAM Main\nVAR\nworker : FB_Worker;\nEND_VAR\n'$'Call()'; Real();\nEND_PROGRAM\n", &[
        "mask\u{1f}PROGRAM Main\nVAR\nworker : FB_Worker;\nEND_VAR\n          ; Real();\nEND_PROGRAM\n",
        "strip\u{1f}PROGRAM Main\nVAR\nworker : FB_Worker;\nEND_VAR\n'$'Call()'; Real();\nEND_PROGRAM\n",
        "scope\u{1f}Main",
        "group\u{1f}VAR",
        "var\u{1f}worker\u{1f}FB_Worker\u{1f}3\u{1f}FB_Worker",
        "end\u{1f}Main\u{1f}6",
        "call\u{1f}Real\u{1f}5\u{1f}12",
    ]),
    ("PROGRAM Main\nVAR\nworker : FB_Worker;\nEND_VAR\n'unfinished $\nEND_PROGRAM\n", &[
        "mask\u{1f}PROGRAM Main\nVAR\nworker : FB_Worker;\nEND_VAR\n             \n           \n",
        "strip\u{1f}PROGRAM Main\nVAR\nworker : FB_Worker;\nEND_VAR\n'unfinished $\nEND_PROGRAM\n",
        "scope\u{1f}Main",
        "group\u{1f}VAR",
        "var\u{1f}worker\u{1f}FB_Worker\u{1f}3\u{1f}FB_Worker",
    ]),
    ("PROGRAM Main\nVAR\nworker : FB_Worker;\nEND_VAR\n(* nested (* x *) *) Real();\nEND_PROGRAM\n", &[
        "mask\u{1f}PROGRAM Main\nVAR\nworker : FB_Worker;\nEND_VAR\n                     Real();\nEND_PROGRAM\n",
        "strip\u{1f}PROGRAM Main\nVAR\nworker : FB_Worker;\nEND_VAR\n                     Real();\nEND_PROGRAM\n",
        "comment\u{1f}nested (* x *)",
        "scope\u{1f}Main",
        "group\u{1f}VAR",
        "var\u{1f}worker\u{1f}FB_Worker\u{1f}3\u{1f}FB_Worker",
        "end\u{1f}Main\u{1f}6",
        "call\u{1f}Real\u{1f}5\u{1f}21",
    ]),
    ("PROGRAM Main\nVAR\nworker : FB_Worker;\nEND_VAR\n(* open (* x *)\nEND_PROGRAM\n", &[
        "mask\u{1f}PROGRAM Main\nVAR\nworker : FB_Worker;\nEND_VAR\n               \n           \n",
        "strip\u{1f}PROGRAM Main\nVAR\nworker : FB_Worker;\nEND_VAR\n               \n           \n",
        "comment\u{1f}open (* x *)\nEND_PROGRAM",
        "scope\u{1f}Main",
        "group\u{1f}VAR",
        "var\u{1f}worker\u{1f}FB_Worker\u{1f}3\u{1f}FB_Worker",
    ]),
    ("PROGRAM Main\nVAR\nworker : FB_Worker;\nEND_VAR\n// Comment()\r\nReal();\nEND_PROGRAM\n", &[
        "mask\u{1f}PROGRAM Main\nVAR\nworker : FB_Worker;\nEND_VAR\n            \r\nReal();\nEND_PROGRAM\n",
        "strip\u{1f}PROGRAM Main\nVAR\nworker : FB_Worker;\nEND_VAR\n            \r\nReal();\nEND_PROGRAM\n",
        "comment\u{1f}Comment()",
        "scope\u{1f}Main",
        "group\u{1f}VAR",
        "var\u{1f}worker\u{1f}FB_Worker\u{1f}3\u{1f}FB_Worker",
        "end\u{1f}Main\u{1f}7",
        "call\u{1f}Real\u{1f}6\u{1f}0",
    ]),
    ("PROGRAM Main\nVAR\nworker : FB_Worker;\nEND_VAR\n{attribute 'qualified_only'} Real();\nEND_PROGRAM\n", &[
        "mask\u{1f}PROGRAM Main\nVAR\nworker : FB_Worker;\nEND_VAR\n                             Real();\nEND_PROGRAM\n",
        "strip\u{1f}PROGRAM Main\nVAR\nworker : FB_Worker;\nEND_VAR\n{attribute 'qualified_only'} Real();\nEND_PROGRAM\n",
        "scope\u{1f}Main",
        "group\u{1f}VAR",
        "var\u{1f}worker\u{1f}FB_Worker\u{1f}3\u{1f}FB_Worker",
        "end\u{1f}Main\u{1f}6",
        "call\u{1f}Real\u{1f}5\u{1f}29",
    ]),
    ("PROGRAM Main\nVAR\nworker : FB_Worker;\nEND_VAR\n{ attributeX Fake() } Real();\nEND_PROGRAM\n", &[
        "mask\u{1f}PROGRAM Main\nVAR\nworker : FB_Worker;\nEND_VAR\n                      Real();\nEND_PROGRAM\n",
        "strip\u{1f}PROGRAM Main\nVAR\nworker : FB_Worker;\nEND_VAR\n                      Real();\nEND_PROGRAM\n",
        "scope\u{1f}Main",
        "group\u{1f}VAR",
        "var\u{1f}worker\u{1f}FB_Worker\u{1f}3\u{1f}FB_Worker",
        "end\u{1f}Main\u{1f}6",
        "call\u{1f}Real\u{1f}5\u{1f}22",
    ]),
    ("PROGRAM Main\nVAR\nworker : FB_Worker;\nEND_VAR\n{ATTRIBUTE😀 Fake()} Real();\nEND_PROGRAM\n", &[
        "mask\u{1f}PROGRAM Main\nVAR\nworker : FB_Worker;\nEND_VAR\n                     Real();\nEND_PROGRAM\n",
        "strip\u{1f}PROGRAM Main\nVAR\nworker : FB_Worker;\nEND_VAR\n{ATTRIBUTE😀 Fake()} Real();\nEND_PROGRAM\n",
        "scope\u{1f}Main",
        "group\u{1f}VAR",
        "var\u{1f}worker\u{1f}FB_Worker\u{1f}3\u{1f}FB_Worker",
        "end\u{1f}Main\u{1f}6",
        "call\u{1f}Real\u{1f}5\u{1f}21",
    ]),
    ("PROGRAM Main\nVAR\nworker : FB_Worker;\nEND_VAR\n{other {Nested()} Tail()} Real();\nEND_PROGRAM\n", &[
        "mask\u{1f}PROGRAM Main\nVAR\nworker : FB_Worker;\nEND_VAR\n                  Tail()} Real();\nEND_PROGRAM\n",
        "strip\u{1f}PROGRAM Main\nVAR\nworker : FB_Worker;\nEND_VAR\n                  Tail()} Real();\nEND_PROGRAM\n",
        "scope\u{1f}Main",
        "group\u{1f}VAR",
        "var\u{1f}worker\u{1f}FB_Worker\u{1f}3\u{1f}FB_Worker",
        "end\u{1f}Main\u{1f}6",
        "call\u{1f}Tail\u{1f}5\u{1f}18",
        "call\u{1f}Real\u{1f}5\u{1f}26",
    ]),
    ("PROGRAM Main\nVAR\nworker : FB_Worker;\nEND_VAR\n.Bad(); . A(); 1Blocked(); _Ignore();\nEND_PROGRAM\n", &[
        "mask\u{1f}PROGRAM Main\nVAR\nworker : FB_Worker;\nEND_VAR\n.Bad(); . A(); 1Blocked(); _Ignore();\nEND_PROGRAM\n",
        "strip\u{1f}PROGRAM Main\nVAR\nworker : FB_Worker;\nEND_VAR\n.Bad(); . A(); 1Blocked(); _Ignore();\nEND_PROGRAM\n",
        "scope\u{1f}Main",
        "group\u{1f}VAR",
        "var\u{1f}worker\u{1f}FB_Worker\u{1f}3\u{1f}FB_Worker",
        "end\u{1f}Main\u{1f}6",
        "call\u{1f}A\u{1f}5\u{1f}10",
    ]),
    ("PROGRAM Main\nVAR\nworker : FB_Worker;\nEND_VAR\nA.B.C(); A..Bad(); A.(Bad());\nEND_PROGRAM\n", &[
        "mask\u{1f}PROGRAM Main\nVAR\nworker : FB_Worker;\nEND_VAR\nA.B.C(); A..Bad(); A.(Bad());\nEND_PROGRAM\n",
        "strip\u{1f}PROGRAM Main\nVAR\nworker : FB_Worker;\nEND_VAR\nA.B.C(); A..Bad(); A.(Bad());\nEND_PROGRAM\n",
        "scope\u{1f}Main",
        "group\u{1f}VAR",
        "var\u{1f}worker\u{1f}FB_Worker\u{1f}3\u{1f}FB_Worker",
        "end\u{1f}Main\u{1f}6",
        "call\u{1f}A.B.C\u{1f}5\u{1f}0",
        "call\u{1f}Bad\u{1f}5\u{1f}22",
    ]),
    ("PROGRAM Main\nVAR\nworker : FB_Worker;\nEND_VAR\n😀A(); аB(); A😀B();\nEND_PROGRAM\n", &[
        "mask\u{1f}PROGRAM Main\nVAR\nworker : FB_Worker;\nEND_VAR\n😀A(); аB(); A😀B();\nEND_PROGRAM\n",
        "strip\u{1f}PROGRAM Main\nVAR\nworker : FB_Worker;\nEND_VAR\n😀A(); аB(); A😀B();\nEND_PROGRAM\n",
        "scope\u{1f}Main",
        "group\u{1f}VAR",
        "var\u{1f}worker\u{1f}FB_Worker\u{1f}3\u{1f}FB_Worker",
        "end\u{1f}Main\u{1f}6",
        "call\u{1f}A\u{1f}5\u{1f}2",
        "call\u{1f}B\u{1f}5\u{1f}8",
        "call\u{1f}B\u{1f}5\u{1f}16",
    ]),
    ("PROGRAM Main\nVAR\nworker : FB_Worker;\nEND_VAR\nTON(); int_to_real(); custom_to_int(); NS.TON();\nEND_PROGRAM\n", &[
        "mask\u{1f}PROGRAM Main\nVAR\nworker : FB_Worker;\nEND_VAR\nTON(); int_to_real(); custom_to_int(); NS.TON();\nEND_PROGRAM\n",
        "strip\u{1f}PROGRAM Main\nVAR\nworker : FB_Worker;\nEND_VAR\nTON(); int_to_real(); custom_to_int(); NS.TON();\nEND_PROGRAM\n",
        "scope\u{1f}Main",
        "group\u{1f}VAR",
        "var\u{1f}worker\u{1f}FB_Worker\u{1f}3\u{1f}FB_Worker",
        "end\u{1f}Main\u{1f}6",
        "call\u{1f}custom_to_int\u{1f}5\u{1f}22",
        "call\u{1f}NS.TON\u{1f}5\u{1f}39",
    ]),
    ("PROGRAM Main\nVAR\nworker : FB_Worker;\nEND_VAR\nA(B(C())); A(); a();\nEND_PROGRAM\n", &[
        "mask\u{1f}PROGRAM Main\nVAR\nworker : FB_Worker;\nEND_VAR\nA(B(C())); A(); a();\nEND_PROGRAM\n",
        "strip\u{1f}PROGRAM Main\nVAR\nworker : FB_Worker;\nEND_VAR\nA(B(C())); A(); a();\nEND_PROGRAM\n",
        "scope\u{1f}Main",
        "group\u{1f}VAR",
        "var\u{1f}worker\u{1f}FB_Worker\u{1f}3\u{1f}FB_Worker",
        "end\u{1f}Main\u{1f}6",
        "call\u{1f}A\u{1f}5\u{1f}0",
        "call\u{1f}B\u{1f}5\u{1f}2",
        "call\u{1f}C\u{1f}5\u{1f}4",
        "call\u{1f}A\u{1f}5\u{1f}11",
        "call\u{1f}a\u{1f}5\u{1f}16",
    ]),
    ("PROGRAM Main\nVAR\nworker : FB_Worker;\nEND_VAR\nA\n(); A\r(); A (); A();\nEND_PROGRAM\n", &[
        "mask\u{1f}PROGRAM Main\nVAR\nworker : FB_Worker;\nEND_VAR\nA\n(); A\r(); A (); A();\nEND_PROGRAM\n",
        "strip\u{1f}PROGRAM Main\nVAR\nworker : FB_Worker;\nEND_VAR\nA\n(); A\r(); A (); A();\nEND_PROGRAM\n",
        "scope\u{1f}Main",
        "group\u{1f}VAR",
        "var\u{1f}worker\u{1f}FB_Worker\u{1f}3\u{1f}FB_Worker",
        "end\u{1f}Main\u{1f}7",
        "call\u{1f}A\u{1f}6\u{1f}4",
        "call\u{1f}A\u{1f}6\u{1f}10",
    ]),
    ("PROGRAM A\nVAR\na : T;\nEND_PROGRAM\n", &[
        "mask\u{1f}PROGRAM A\nVAR\na : T;\nEND_PROGRAM\n",
        "strip\u{1f}PROGRAM A\nVAR\na : T;\nEND_PROGRAM\n",
        "scope\u{1f}A",
        "end\u{1f}A\u{1f}4",
    ]),
    ("FUNCTION_BLOCK A\nVAR\na : T;\nEND_VAR\nMETHOD M\nVAR\nb : B;\nEND_VAR\nEND_METHOD\nVAR\nc : C;\nEND_VAR\nEND_FUNCTION_BLOCK", &[
        "mask\u{1f}FUNCTION_BLOCK A\nVAR\na : T;\nEND_VAR\nMETHOD M\nVAR\nb : B;\nEND_VAR\nEND_METHOD\nVAR\nc : C;\nEND_VAR\nEND_FUNCTION_BLOCK",
        "strip\u{1f}FUNCTION_BLOCK A\nVAR\na : T;\nEND_VAR\nMETHOD M\nVAR\nb : B;\nEND_VAR\nEND_METHOD\nVAR\nc : C;\nEND_VAR\nEND_FUNCTION_BLOCK",
        "scope\u{1f}A",
        "group\u{1f}VAR",
        "var\u{1f}a\u{1f}T\u{1f}3\u{1f}T",
        "scope\u{1f}M",
        "group\u{1f}VAR",
        "var\u{1f}b\u{1f}B\u{1f}7\u{1f}B",
        "end\u{1f}M\u{1f}9",
        "end\u{1f}A\u{1f}13",
    ]),
    ("PROGRAM A\nVAR\na : T;\nEND_VAR\nEND_PROGRAM\nPROGRAM A\nVAR_OUTPUT\nb : U;\nEND_VAR\nEND_PROGRAM", &[
        "mask\u{1f}PROGRAM A\nVAR\na : T;\nEND_VAR\nEND_PROGRAM\nPROGRAM A\nVAR_OUTPUT\nb : U;\nEND_VAR\nEND_PROGRAM",
        "strip\u{1f}PROGRAM A\nVAR\na : T;\nEND_VAR\nEND_PROGRAM\nPROGRAM A\nVAR_OUTPUT\nb : U;\nEND_VAR\nEND_PROGRAM",
        "scope\u{1f}A",
        "group\u{1f}VAR_OUTPUT",
        "var\u{1f}b\u{1f}U\u{1f}8\u{1f}U",
        "end\u{1f}A\u{1f}10",
    ]),
    ("FUNCTION_BLOCK A EXTENDS First\nEND_FUNCTION_BLOCK\nFUNCTION_BLOCK A EXTENDS Second IMPLEMENTS I\nEND_FUNCTION_BLOCK", &[
        "mask\u{1f}FUNCTION_BLOCK A EXTENDS First\nEND_FUNCTION_BLOCK\nFUNCTION_BLOCK A EXTENDS Second IMPLEMENTS I\nEND_FUNCTION_BLOCK",
        "strip\u{1f}FUNCTION_BLOCK A EXTENDS First\nEND_FUNCTION_BLOCK\nFUNCTION_BLOCK A EXTENDS Second IMPLEMENTS I\nEND_FUNCTION_BLOCK",
        "scope\u{1f}A",
        "inherit\u{1f}A\u{1f}Second\u{1f}I",
        "end\u{1f}A\u{1f}4",
    ]),
    ("CLASS A\nMETHOD Run\nEND_CLASS\nEND_METHOD\nEND_CLASS", &[
        "mask\u{1f}CLASS A\nMETHOD Run\nEND_CLASS\nEND_METHOD\nEND_CLASS",
        "strip\u{1f}CLASS A\nMETHOD Run\nEND_CLASS\nEND_METHOD\nEND_CLASS",
        "scope\u{1f}Run",
        "end\u{1f}Run\u{1f}4",
        "end\u{1f}A\u{1f}5",
    ]),
    ("PROGRAM Main\nVAR\n(* before\n a: Wrong;\n*)\nb : Right;\nEND_VAR\nEND_PROGRAM", &[
        "mask\u{1f}PROGRAM Main\nVAR\n         \n          \n  \nb : Right;\nEND_VAR\nEND_PROGRAM",
        "strip\u{1f}PROGRAM Main\nVAR\n         \n          \n  \nb : Right;\nEND_VAR\nEND_PROGRAM",
        "comment\u{1f}before\n a: Wrong;",
        "scope\u{1f}Main",
        "group\u{1f}VAR",
        "var\u{1f}b\u{1f}Right\u{1f}6\u{1f}Right",
        "end\u{1f}Main\u{1f}8",
    ]),
];
