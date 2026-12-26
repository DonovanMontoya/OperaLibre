# python3 -I tap_model.py ENCODER.onnx OUT.onnx NAME...   a copy of a model that also answers with these inner numbers.
# Protobuf joins repeated fragments of a message, so a second piece of the graph with only outputs is enough.
import sys,shutil
def v(n):
    o=b''
    while n>127:o+=bytes([n&127|128]);n>>=7
    return o+bytes([n])
def f(n,b):return v(n<<3|2)+v(len(b))+b
shutil.copyfile(sys.argv[1],sys.argv[2])
g=b''.join(f(12,f(1,x.encode())+f(2,f(1,b'\x08\x01'))) for x in sys.argv[3:])
open(sys.argv[2],'ab').write(f(7,g))
