
## micro-1-d1

| case | baseline avg | candidate-budget avg | Δ avg | baseline max | candidate-budget max | overruns |
|---|--:|--:|--:|--:|--:|--:|
| idle | 90002 | 89074 | -1.0% | 91677 | 90313 | 0→0 |
| four-note-dual-oscillator-glide | 120778 | 117781 | -2.5% | 121759 | 118552 | 0→0 |
| one-note-default | 93092 | 91645 | -1.6% | 94233 | 92537 | 0→0 |
| U1-001-one-note | 251138 | 250950 | -0.1% | 254023 | 253327 | 0→0 |
| U1-001-four-notes | 251304 | 251099 | -0.1% | 254215 | 253663 | 0→0 |
| U1-001-four-notes-effects-off | 207970 | 207816 | -0.1% | 209202 | 209003 | 0→0 |
| U1-001-four-notes-flat-osc1-shape | 243762 | 243430 | -0.1% | 246477 | 245706 | 0→0 |
| U1-001-four-notes-static-filter | 246414 | 244680 | -0.7% | 249543 | 247701 | 0→0 |
| U1-001-four-notes-no-modulation | 158132 | 155165 | -1.9% | 160369 | 157857 | 0→0 |
| four-note-osc1-saw | 98220 | 97116 | -1.1% | 99295 | 98167 | 0→0 |
| four-note-osc1-triangle | 100029 | 100813 | +0.8% | 100949 | 101549 | 0→0 |
| four-note-osc1-sawtri | 96930 | 96567 | -0.4% | 97778 | 97817 | 0→0 |
| four-note-osc1-pulse-square | 94862 | 93555 | -1.4% | 96409 | 94475 | 0→0 |
| four-note-osc1-pulse-wide | 94861 | 93540 | -1.4% | 95528 | 94337 | 0→0 |
| four-note-osc1-pulse-extreme | 94872 | 93549 | -1.4% | 95985 | 94455 | 0→0 |
| four-note-osc1-pulse-lfo-unrouted | 106528 | 105210 | -1.2% | 107459 | 106290 | 0→0 |
| four-note-osc1-pulse-direct-pwm | 108822 | 107463 | -1.2% | 110749 | 109251 | 0→0 |
| four-note-osc1-pulse-dc-shape | 108409 | 106598 | -1.7% | 109954 | 107625 | 0→0 |
| four-note-osc1-pulse-pwm | 109622 | 108213 | -1.3% | 110909 | 109359 | 0→0 |
| four-note-dual-oscillator | 98222 | 97108 | -1.1% | 99225 | 98133 | 0→0 |
| four-note-hard-sync | 100470 | 99517 | -0.9% | 101291 | 100325 | 0→0 |
| four-lane-divergent-mips | 98836 | 97806 | -1.0% | 99721 | 98481 | 0→0 |
| four-note-pitch-mip-crossing | 135473 | 132704 | -2.0% | 136447 | 133595 | 0→0 |
| four-note-filter-static | 98095 | 96954 | -1.2% | 99158 | 97931 | 0→0 |
| four-note-filter-lfo-unrouted | 109694 | 108580 | -1.0% | 110743 | 109861 | 0→0 |
| four-note-filter-cutoff-dc | 108357 | 106729 | -1.5% | 109633 | 108015 | 0→0 |
| four-note-filter-cutoff-direct-lfo | 111722 | 110569 | -1.0% | 113039 | 111936 | 0→0 |
| four-note-filter-cutoff-matrix-lfo | 111730 | 110597 | -1.0% | 112903 | 111743 | 0→0 |
| four-note-saw-reverb | 160542 | 156080 | -2.8% | 163115 | 158385 | 0→0 |
| four-note-triangle-reverb | 162886 | 158993 | -2.4% | 165671 | 161295 | 0→0 |
| four-note-pwm-reverb | 173076 | 170503 | -1.5% | 175859 | 172614 | 0→0 |
| four-note-cutoff-lfo-reverb | 175408 | 172513 | -1.7% | 178567 | 174514 | 0→0 |
| four-note-dual-oscillator-reverb | 160529 | 156087 | -2.8% | 163313 | 157877 | 0→0 |
| four-note-eight-free-routes-reverb | 222570 | 219616 | -1.3% | 226523 | 222556 | 0→0 |
| four-note-route-saturation-reverb | 281948 | 284666 | +1.0% | 288397 | 290864 | 0→0 |
| effect-transition-control-stress | 139997 | 136483 | -2.5% | 160640 | 154794 | 0→0 |
| four-note-self-oscillation-off | 93367 | 92222 | -1.2% | 94112 | 93229 | 0→0 |
| four-note-self-oscillation-x2 | 93368 | 92154 | -1.3% | 94147 | 93133 | 0→0 |
| four-note-modulation-heavy | 111216 | 110007 | -1.1% | 113465 | 111981 | 0→0 |
| Chorus | 113007 | 112377 | -0.6% | 113824 | 113387 | 0→0 |
| Reverb | 155062 | 150075 | -3.2% | 157591 | 152089 | 0→0 |
| Distortion | 99864 | 98854 | -1.0% | 100803 | 99625 | 0→0 |
| representative-worst-case-off | 175064 | 172635 | -1.4% | 177911 | 174592 | 0→0 |
| control-burst-params-1 | 285050 | 287675 | +0.9% | 291171 | 293713 | 0→0 |
| control-burst-params-2 | 288500 | 291007 | +0.9% | 292707 | 295357 | 0→0 |
| control-burst-params-4 | 291500 | 293700 | +0.8% | 296254 | 297945 | 0→0 |
| control-burst-params-8 | 299506 | 301794 | +0.8% | 304095 | 306173 | 0→0 |
| control-burst-routes-1 | 288687 | 291345 | +0.9% | 295012 | 297359 | 0→0 |
| control-burst-routes-2 | 292805 | 295440 | +0.9% | 299089 | 301827 | 0→0 |
| control-burst-routes-4 | 300289 | 302966 | +0.9% | 306817 | 309029 | 0→0 |
| control-burst-routes-8 | 315384 | 314954 | -0.1% | 322017 | 320516 | 270→32 |

## micro-1-d2

| case | baseline avg | candidate-budget avg | Δ avg | baseline max | candidate-budget max | overruns |
|---|--:|--:|--:|--:|--:|--:|

## micro-1-d4

| case | baseline avg | candidate-budget avg | Δ avg | baseline max | candidate-budget max | overruns |
|---|--:|--:|--:|--:|--:|--:|

## micro-4-d1

| case | baseline avg | candidate-budget avg | Δ avg | baseline max | candidate-budget max | overruns |
|---|--:|--:|--:|--:|--:|--:|
| idle | 129140 | 129639 | +0.4% | 131627 | 131897 | 0→0 |
| four-note-dual-oscillator-glide | 182823 | 183451 | +0.3% | 184529 | 185323 | 0→0 |
| one-note-default | 130290 | 130856 | +0.4% | 132777 | 133123 | 0→0 |
| U1-001-one-note | 338094 | 338215 | +0.0% | 342301 | 342417 | 3072→1536 |
| U1-001-four-notes | 344698 | 344929 | +0.1% | 347483 | 347829 | 3072→1536 |
| U1-001-four-notes-effects-off | 318718 | 318719 | +0.0% | 321909 | 321769 | 221→101 |
| U1-001-four-notes-flat-osc1-shape | 331219 | 331490 | +0.1% | 333895 | 333927 | 3072→1536 |
| U1-001-four-notes-static-filter | 329973 | 330145 | +0.1% | 333469 | 333453 | 3072→1536 |
| U1-001-four-notes-no-modulation | 212002 | 212099 | +0.0% | 214633 | 214257 | 0→0 |
| four-note-osc1-saw | 142554 | 143825 | +0.9% | 144403 | 145620 | 0→0 |
| four-note-osc1-triangle | 150715 | 151539 | +0.5% | 152305 | 152862 | 0→0 |
| four-note-osc1-sawtri | 147334 | 148245 | +0.6% | 149305 | 150294 | 0→0 |
| four-note-osc1-pulse-square | 143061 | 143696 | +0.4% | 145499 | 145852 | 0→0 |
| four-note-osc1-pulse-wide | 143188 | 143742 | +0.4% | 145143 | 145628 | 0→0 |
| four-note-osc1-pulse-extreme | 143038 | 143677 | +0.4% | 145535 | 145454 | 0→0 |
| four-note-osc1-pulse-lfo-unrouted | 156660 | 157042 | +0.2% | 158727 | 158840 | 0→0 |
| four-note-osc1-pulse-direct-pwm | 161405 | 161768 | +0.2% | 165639 | 165398 | 0→0 |
| four-note-osc1-pulse-dc-shape | 156754 | 157199 | +0.3% | 158715 | 159366 | 0→0 |
| four-note-osc1-pulse-pwm | 162844 | 163188 | +0.2% | 165339 | 165888 | 0→0 |
| four-note-dual-oscillator | 142544 | 143814 | +0.9% | 144711 | 146076 | 0→0 |
| four-note-hard-sync | 148385 | 149367 | +0.7% | 149719 | 150440 | 0→0 |
| four-lane-divergent-mips | 143212 | 144504 | +0.9% | 145319 | 146164 | 0→0 |
| four-note-pitch-mip-crossing | 197650 | 198280 | +0.3% | 199887 | 200087 | 0→0 |
| four-note-filter-static | 142250 | 143418 | +0.8% | 144145 | 145400 | 0→0 |
| four-note-filter-lfo-unrouted | 155751 | 156315 | +0.4% | 157611 | 158744 | 0→0 |
| four-note-filter-cutoff-dc | 145264 | 145802 | +0.4% | 147059 | 147881 | 0→0 |
| four-note-filter-cutoff-direct-lfo | 148583 | 149513 | +0.6% | 150821 | 151952 | 0→0 |
| four-note-filter-cutoff-matrix-lfo | 148544 | 149443 | +0.6% | 150559 | 151668 | 0→0 |
| four-note-saw-reverb | 184330 | 185141 | +0.4% | 187313 | 188331 | 0→0 |
| four-note-triangle-reverb | 192054 | 192913 | +0.4% | 194915 | 195665 | 0→0 |
| four-note-pwm-reverb | 205436 | 205385 | -0.0% | 208543 | 208861 | 0→0 |
| four-note-cutoff-lfo-reverb | 191145 | 191632 | +0.3% | 194479 | 194843 | 0→0 |
| four-note-dual-oscillator-reverb | 184336 | 185140 | +0.4% | 187577 | 188095 | 0→0 |
| four-note-eight-free-routes-reverb | 238816 | 239017 | +0.1% | 246471 | 246577 | 0→0 |
| four-note-route-saturation-reverb | 331649 | 331755 | +0.0% | 349411 | 349305 | 2804→1410 |
| effect-transition-control-stress | 173727 | 175117 | +0.8% | 187180 | 188916 | 0→0 |
| four-note-self-oscillation-off | 135367 | 136582 | +0.9% | 137471 | 138272 | 0→0 |
| four-note-self-oscillation-x2 | 135364 | 136603 | +0.9% | 137393 | 138360 | 0→0 |
| four-note-modulation-heavy | 159483 | 159661 | +0.1% | 162171 | 162310 | 0→0 |
| Chorus | 148060 | 149742 | +1.1% | 149993 | 151640 | 0→0 |
| Reverb | 176110 | 176907 | +0.5% | 179405 | 180079 | 0→0 |
| Distortion | 140140 | 141413 | +0.9% | 142109 | 143110 | 0→0 |
| representative-worst-case-off | 203621 | 203583 | -0.0% | 208127 | 207927 | 0→0 |
| control-burst-params-1 | 334315 | 334454 | +0.0% | 351586 | 351422 | 3072→1536 |
| control-burst-params-2 | 338090 | 338249 | +0.0% | 351830 | 352572 | 3072→1536 |
| control-burst-params-4 | 338947 | 339030 | +0.0% | 353912 | 354200 | 3072→1536 |
| control-burst-params-8 | 349046 | 349201 | +0.0% | 364572 | 365982 | 3072→1536 |
| control-burst-routes-1 | 339157 | 339272 | +0.0% | 356968 | 357008 | 3072→1536 |
| control-burst-routes-2 | 339835 | 340017 | +0.1% | 357164 | 357112 | 3072→1536 |
| control-burst-routes-4 | 340681 | 340822 | +0.0% | 358182 | 358100 | 3072→1536 |
| control-burst-routes-8 | 342894 | 343026 | +0.0% | 360940 | 361616 | 3072→1536 |

## micro-4-d2

| case | baseline avg | candidate-budget avg | Δ avg | baseline max | candidate-budget max | overruns |
|---|--:|--:|--:|--:|--:|--:|
| idle | 96784 | 97166 | +0.4% | 99177 | 99331 | 0→0 |
| four-note-dual-oscillator-glide | 125510 | 126155 | +0.5% | 127217 | 127689 | 0→0 |
| one-note-default | 97642 | 97156 | -0.5% | 99936 | 99333 | 0→0 |
| U1-001-one-note | 233728 | 234419 | +0.3% | 237977 | 238093 | 0→0 |
| U1-001-four-notes | 238196 | 239336 | +0.5% | 241303 | 242411 | 0→0 |
| U1-001-four-notes-effects-off | 214086 | 214999 | +0.4% | 216491 | 217575 | 0→0 |
| U1-001-four-notes-flat-osc1-shape | 232106 | 233178 | +0.5% | 234463 | 236865 | 0→0 |
| U1-001-four-notes-static-filter | 233209 | 234264 | +0.5% | 235893 | 236829 | 0→0 |
| U1-001-four-notes-no-modulation | 165173 | 165463 | +0.2% | 167869 | 167661 | 0→0 |
| four-note-osc1-saw | 108120 | 108484 | +0.3% | 110007 | 110289 | 0→0 |
| four-note-osc1-triangle | 115852 | 115687 | -0.1% | 117315 | 117067 | 0→0 |
| four-note-osc1-sawtri | 112522 | 112395 | -0.1% | 114264 | 114141 | 0→0 |
| four-note-osc1-pulse-square | 108750 | 108775 | +0.0% | 110988 | 110571 | 0→0 |
| four-note-osc1-pulse-wide | 108824 | 108817 | -0.0% | 110544 | 110454 | 0→0 |
| four-note-osc1-pulse-extreme | 108718 | 108756 | +0.0% | 110634 | 110885 | 0→0 |
| four-note-osc1-pulse-lfo-unrouted | 115772 | 115898 | +0.1% | 117560 | 117737 | 0→0 |
| four-note-osc1-pulse-direct-pwm | 118137 | 117858 | -0.2% | 120850 | 120105 | 0→0 |
| four-note-osc1-pulse-dc-shape | 115780 | 115961 | +0.2% | 117874 | 117777 | 0→0 |
| four-note-osc1-pulse-pwm | 118932 | 118430 | -0.4% | 121394 | 120583 | 0→0 |
| four-note-dual-oscillator | 108115 | 108493 | +0.3% | 109887 | 110184 | 0→0 |
| four-note-hard-sync | 114008 | 114609 | +0.5% | 115157 | 116013 | 0→0 |
| four-lane-divergent-mips | 108836 | 109170 | +0.3% | 110894 | 111330 | 0→0 |
| four-note-pitch-mip-crossing | 153003 | 153239 | +0.2% | 155901 | 155739 | 0→0 |
| four-note-filter-static | 107916 | 108248 | +0.3% | 109776 | 109955 | 0→0 |
| four-note-filter-lfo-unrouted | 114960 | 115361 | +0.3% | 117009 | 117448 | 0→0 |
| four-note-filter-cutoff-dc | 107182 | 107150 | -0.0% | 109266 | 108659 | 0→0 |
| four-note-filter-cutoff-direct-lfo | 109191 | 109288 | +0.1% | 111361 | 111114 | 0→0 |
| four-note-filter-cutoff-matrix-lfo | 109154 | 109267 | +0.1% | 110887 | 110909 | 0→0 |
| four-note-saw-reverb | 148110 | 148430 | +0.2% | 151609 | 151677 | 0→0 |
| four-note-triangle-reverb | 156559 | 156776 | +0.1% | 159659 | 159241 | 0→0 |
| four-note-pwm-reverb | 159653 | 159129 | -0.3% | 162909 | 162357 | 0→0 |
| four-note-cutoff-lfo-reverb | 149030 | 149601 | +0.4% | 152331 | 152699 | 0→0 |
| four-note-dual-oscillator-reverb | 148102 | 148436 | +0.2% | 151349 | 151399 | 0→0 |
| four-note-eight-free-routes-reverb | 175738 | 176271 | +0.3% | 181423 | 181543 | 0→0 |
| four-note-route-saturation-reverb | 239996 | 241304 | +0.5% | 255539 | 256415 | 0→0 |
| effect-transition-control-stress | 138084 | 138290 | +0.1% | 151200 | 151204 | 0→0 |
| four-note-self-oscillation-off | 101891 | 102047 | +0.2% | 103826 | 104009 | 0→0 |
| four-note-self-oscillation-x2 | 101891 | 102045 | +0.2% | 103846 | 103687 | 0→0 |
| four-note-modulation-heavy | 119732 | 120195 | +0.4% | 122488 | 122450 | 0→0 |
| Chorus | 114177 | 114419 | +0.2% | 116189 | 116208 | 0→0 |
| Reverb | 140688 | 141008 | +0.2% | 143887 | 144119 | 0→0 |
| Distortion | 106024 | 106327 | +0.3% | 107991 | 108008 | 0→0 |
| representative-worst-case-off | 161678 | 162124 | +0.3% | 165805 | 166387 | 0→0 |
| control-burst-params-1 | 242854 | 244169 | +0.5% | 258550 | 259647 | 0→0 |
| control-burst-params-2 | 245923 | 247513 | +0.6% | 259680 | 261483 | 0→0 |
| control-burst-params-4 | 248640 | 250264 | +0.7% | 262282 | 264491 | 0→0 |
| control-burst-params-8 | 258189 | 259909 | +0.7% | 272260 | 274129 | 0→0 |
| control-burst-routes-1 | 247530 | 248889 | +0.5% | 262958 | 264543 | 0→0 |
| control-burst-routes-2 | 252242 | 253636 | +0.6% | 267962 | 269368 | 0→0 |
| control-burst-routes-4 | 261134 | 262570 | +0.5% | 276760 | 277792 | 0→0 |
| control-burst-routes-8 | 279206 | 280560 | +0.5% | 294816 | 296256 | 0→0 |

## micro-4-d4

| case | baseline avg | candidate-budget avg | Δ avg | baseline max | candidate-budget max | overruns |
|---|--:|--:|--:|--:|--:|--:|
