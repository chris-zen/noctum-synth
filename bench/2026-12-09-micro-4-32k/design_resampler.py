import numpy as np
from scipy import signal
def gen(L,fin,fp,fst,per,name):
    fs=L*fin; n=per*L
    h=signal.remez(n,[0,fp,fst,fs/2],[L,0],weight=[1,30],fs=fs)
    ph=np.array([h[t::L] for t in range(L)])
    print(f"const {name}: [[f32; {per}]; {L}] = [")
    for t in range(L):
        print("    [")
        for c in ph[t]: print(f"        {np.format_float_positional(np.float32(c),unique=True)},")
        print("    ],")
    print("];")
gen(3,32000,12500,19000,16,"THREE_TO_TWO")
gen(4,36000,15000,22000,16,"FOUR_TO_THREE")
