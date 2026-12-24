use crate::cpu::*;

pub fn dump_regs(c: &Cpu) -> String {
    format!(
        "EAX={:08x} EBX={:08x} ECX={:08x} EDX={:08x} ESI={:08x} EDI={:08x} EBP={:08x} ESP={:08x}\n\
         CS={:04x} DS={:04x} ES={:04x} SS={:04x} FS={:04x} GS={:04x} EIP={:08x} FL={:08x} icount={}",
        c.r[EAX], c.r[EBX], c.r[ECX], c.r[EDX], c.r[ESI], c.r[EDI], c.r[EBP], c.r[ESP],
        c.sreg[CS], c.sreg[DS], c.sreg[ES], c.sreg[SS], c.sreg[FS], c.sreg[GS], c.eip, c.flags, c.icount
    )
}
