#!/bin/bash
# make_audio.sh DIR   makes the test recordings: synthetic speech (flite, five voices), noise, silence and very short files.
D=$1; mkdir -p "$D"; cd "$D" || exit 1
say(){ ffmpeg -nostdin -loglevel error -y -f lavfi -i "flite=textfile=$2.txt:voice=$3" -ac 1 -ar 16000 -c:a pcm_s16le "$1.wav"; }
cat > one.txt <<'T'
The harbour was quiet when Eleanor came down the steps with a lantern in her hand. She had counted seventeen boats the evening before, and now there were only sixteen. Nobody else had noticed. "Father," she said, "one of them has gone." He did not look up from his newspaper. "Boats go out, child. That is what they are for."
T
cat > two.txt <<'T'
Chapter twelve. By the third day of the storm the road to the village had disappeared, and with it every hope of a doctor. Mr. Whitfield walked up and down the kitchen, stopping now and then to listen at the door. The clock struck four. Outside, something heavy fell against the wall of the barn, and the horses began to scream. He took his coat, his gloves, and the old brass key that had belonged to his grandmother, and went out into the snow without a word to anyone. It was not courage, he told me years later, but simple impatience. He could no longer bear to sit and wait for the news to come to him. The wind took his hat before he had gone ten steps. He let it go. Beyond the gate there was a light, small and yellow and perfectly still, where no light had any business to be. Perhaps it was a traveller, he thought, or perhaps the reflection of his own lamp upon the ice. He called out twice, and twice the wind carried the sound away. Then the light moved, slowly, as if someone had lifted it from the ground, and it began to come towards him across the field.
T
cat > three.txt <<'T'
In 1887, the company sold 3,400 bicycles at twelve pounds each; by the following spring, that number had doubled. What had changed? Not the price, and certainly not the weather. Dr. Hughes believed it was the photograph in the evening paper: a young woman, laughing, with both feet off the pedals.
T
say one_slt one slt; say one_awb one awb; say one_rms one rms; say one_kal one kal16
say two_slt two slt; say two_rms two rms; say two_awb two awb; say three_slt three slt; say three_kal three kal; say three_rms three rms
ffmpeg -nostdin -loglevel error -y -i two_slt.wav -i two_rms.wav -i one_awb.wav -i three_slt.wav -i two_awb.wav -filter_complex '[0][1][2][3][4]concat=n=5:v=0:a=1' -c:a pcm_s16le long.wav
cat two.txt two.txt one.txt three.txt two.txt > long.txt
ffmpeg -nostdin -loglevel error -y -i two_rms.wav -filter_complex 'anoisesrc=r=16000:a=0.02:c=pink:s=7[n];[0][n]amix=inputs=2:duration=first:normalize=0' -c:a pcm_s16le noisy.wav
ffmpeg -nostdin -loglevel error -y -i two_awb.wav -af 'aecho=0.8:0.7:60|90:0.35|0.25,atempo=1.25' -ar 16000 -c:a pcm_s16le room.wav
ffmpeg -nostdin -loglevel error -y -i one_slt.wav -ar 22050 -c:a pcm_s16le rate22.wav
ffmpeg -nostdin -loglevel error -y -i one_slt.wav -ar 44100 -ac 2 -c:a pcm_s16le stereo44.wav
ffmpeg -nostdin -loglevel error -y -i one_rms.wav -c:a aac -b:a 48k book.m4a
ffmpeg -nostdin -loglevel error -y -i three_slt.wav -c:a libmp3lame -b:a 64k book.mp3
ffmpeg -nostdin -loglevel error -y -f lavfi -i anullsrc=r=16000:cl=mono -t 5 -c:a pcm_s16le silence.wav
for n in 0 79 1599 1600 1700 3000 8000; do ffmpeg -nostdin -loglevel error -y -i one_slt.wav -af "atrim=start_sample=9000:end_sample=$((9000+n)),asetpts=N/SR/TB" -c:a pcm_s16le short$n.wav; done
