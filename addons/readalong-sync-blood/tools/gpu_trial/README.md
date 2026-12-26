A trial that is not part of the add-on: see "The graphics card" in ../../README.md. Both kernels multiply 16-bit rows by 8-bit weights exactly.

    gcc -O2 try.c -o try -ldl
    python3 gen.py > whole.ptx;               ./try whole.ptx 64 64 256      # in whole numbers
    python3 gen2.py 64 128 32 16 > float.ptx; ./try float.ptx 64 128 128     # in floats, a little faster
    blood build card.main --release -o card.bin; ./card.bin whole.ptx        # the first from Blood, linked with libcuda
