/* STM32H723ZGTx Memory Map (1024 KB Flash, 320 KB AXI SRAM [DMA1/2 accessible], 128 KB DTCM, 32 KB D2 SRAM) */
MEMORY
{
  FLASH   : ORIGIN = 0x08000000, LENGTH = 1024K
  /* Default RAM (.data, .bss, stack, Embassy task arena) resides in AXI SRAM so DMA1/DMA2
     transfers for USART1, USART3, I2C1, and TIM1 never fault against CPU-only DTCM (RM0468). */
  RAM     : ORIGIN = 0x24000000, LENGTH = 320K
  DTCM    : ORIGIN = 0x20000000, LENGTH = 128K
  SRAM_D2 : ORIGIN = 0x30000000, LENGTH = 32K
}
