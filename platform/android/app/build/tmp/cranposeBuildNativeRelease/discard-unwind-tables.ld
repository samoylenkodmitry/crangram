SECTIONS {
  /DISCARD/ : {
    *(.eh_frame) *(.gcc_except_table .gcc_except_table.*)
    *(.ARM.exidx .ARM.exidx.*) *(.ARM.extab .ARM.extab.*)
  }
} INSERT AFTER .text;
