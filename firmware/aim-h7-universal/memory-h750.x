/* STM32H750VBTx Memory Map (128 KB Flash, 512 KB AXI SRAM [DMA1/2 accessible], 128 KB DTCM, 288 KB D2 SRAM) */
MEMORY
{
  FLASH   : ORIGIN = 0x08000000, LENGTH = 128K
  /* Default RAM (.data, .bss, stack, Embassy task arena) resides in AXI SRAM so DMA1/DMA2
     transfers for USART1, USART3, I2C1, and TIM1 never fault against CPU-only DTCM (RM0433). */
  RAM     : ORIGIN = 0x24000000, LENGTH = 512K
  DTCM    : ORIGIN = 0x20000000, LENGTH = 128K
  SRAM_D2 : ORIGIN = 0x30000000, LENGTH = 288K
}
